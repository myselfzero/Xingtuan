use crate::collector::Store;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindowBuilder};
use xingtuan::ledger;

#[derive(Debug, Copy, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Float,
    Rail,
    Hidden,
}

use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, Copy, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Left,
    #[default]
    Right,
    Top,
    Bottom,
}
impl Edge {
    fn nearest(x: i32, y: i32, width: i32, height: i32) -> Self {
        [
            (x, Self::Left),
            (width - x, Self::Right),
            (y, Self::Top),
            (height - y, Self::Bottom),
        ]
        .into_iter()
        .min_by_key(|item| item.0)
        .unwrap()
        .1
    }
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct Placement {
    pub mode: Mode,
    #[serde(default)]
    pub size: RailSize,
    edge: Edge,
    along: f64,
    monitor: Option<(i32, i32)>,
}
#[derive(Debug, Copy, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RailSize {
    #[default]
    Small,
    Medium,
    Large,
}
impl RailSize {
    fn scale(self) -> f64 {
        match self {
            Self::Small => 0.75,
            Self::Medium => 0.875,
            Self::Large => 1.,
        }
    }
}
pub fn size(app: &AppHandle) -> RailSize {
    app.state::<Hud>().placement.lock().unwrap().size
}
#[tauri::command]
pub fn set_size(app: AppHandle, size: RailSize) -> Result<(), String> {
    let mut p = *app.state::<Hud>().placement.lock().unwrap();
    p.size = size;
    apply(&app, p)?;
    let _ = app.emit("rail-size", size);
    Ok(())
}
impl Default for Placement {
    fn default() -> Self {
        Self {
            mode: Mode::Float,
            size: RailSize::default(),
            edge: Edge::Right,
            along: 0.5,
            monitor: None,
        }
    }
}
pub struct Hud {
    pub placement: Mutex<Placement>,
    pub length: AtomicUsize,
}
pub fn rail_length(cfg: &ledger::Settings) -> usize {
    let count = xingtuan::parser::AGENTS
        .iter()
        .filter(|a| !cfg.rail_hidden.contains(**a))
        .count()
        .max(1);
    if count == 1 && !cfg.single_ring {
        242
    } else {
        78 * count + 24
    }
}
pub fn mode(app: &AppHandle) -> Mode {
    app.state::<Hud>().placement.lock().unwrap().mode
}

pub fn restore(db: &rusqlite::Connection, cfg: &ledger::Settings) -> rusqlite::Result<Hud> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS desktop(id INTEGER PRIMARY KEY,mode TEXT)")?;
    use rusqlite::OptionalExtension;
    let raw = db
        .query_row("SELECT mode FROM desktop WHERE id=1", [], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
        .unwrap_or_default();
    let placement = serde_json::from_str::<Placement>(&raw).unwrap_or_else(|_| Placement {
        // 0.3 的关闭按钮会写入 hidden，升级后对应收回侧栏。
        mode: match serde_json::from_str(&raw).unwrap_or_default() {
            Mode::Hidden => Mode::Rail,
            mode => mode,
        },
        ..Default::default()
    });
    Ok(Hud {
        placement: Mutex::new(placement),
        length: AtomicUsize::new(rail_length(cfg)),
    })
}

fn placement(
    p: Placement,
    length: usize,
    area: (i32, i32, u32, u32),
    scale: f64,
) -> (PhysicalSize<u32>, PhysicalPosition<i32>) {
    let (x, y, width, height) = area;
    let length = length as f64;
    let horizontal = matches!(p.edge, Edge::Top | Edge::Bottom);
    let (w, h, gap) = match (p.mode, horizontal) {
        (Mode::Rail, true) => (length, 84., 0.),
        (Mode::Rail, false) => (78., length, 0.),
        _ => (352. * p.size.scale(), 500. * p.size.scale(), 12.),
    };
    let scale = if p.mode == Mode::Rail {
        scale * p.size.scale()
    } else {
        scale
    };
    let px = |n: f64| (n * scale).round() as u32;
    let w = px(w).min(width);
    let h = px(h).min(height);
    let left = width - w;
    let down = height - h;
    let along = |length: u32, item: u32| {
        (length as f64 * p.along - item as f64 / 2.)
            .round()
            .clamp(0., (length - item) as f64) as u32
    };
    let (dx, dy) = match p.edge {
        Edge::Left => (px(gap).min(left), along(height, h)),
        Edge::Right => (left.saturating_sub(px(gap)), along(height, h)),
        Edge::Top => (along(width, w), px(gap).min(down)),
        Edge::Bottom => (along(width, w), down.saturating_sub(px(gap))),
    };
    (
        PhysicalSize::new(w, h),
        PhysicalPosition::new(x + dx as i32, y + dy as i32),
    )
}

#[tauri::command]
pub fn drag_rail(
    app: AppHandle,
    window: tauri::WebviewWindow,
    dx: i32,
    dy: i32,
    finish: bool,
) -> Result<(), String> {
    if window.label() != "hud" || mode(&app) != Mode::Rail {
        return Ok(());
    }
    let cursor = window.cursor_position().map_err(|_| "无法读取鼠标位置")?;
    if !finish {
        return window
            .set_position(PhysicalPosition::new(
                cursor.x as i32 - dx,
                cursor.y as i32 - dy,
            ))
            .map_err(|_| "拖动失败".into());
    }
    let monitor = window
        .monitor_from_point(cursor.x, cursor.y)
        .ok()
        .flatten()
        .or_else(|| window.current_monitor().ok().flatten())
        .ok_or("无法定位屏幕")?;
    let area = monitor.work_area();
    let x = cursor.x as i32 - area.position.x;
    let y = cursor.y as i32 - area.position.y;
    let edge = Edge::nearest(x, y, area.size.width as i32, area.size.height as i32);
    let along = match edge {
        Edge::Top | Edge::Bottom => x as f64 / area.size.width as f64,
        Edge::Left | Edge::Right => y as f64 / area.size.height as f64,
    };
    let p = Placement {
        size: size(&app),
        mode: Mode::Rail,
        edge,
        along: along.clamp(0., 1.),
        monitor: Some((cursor.x as i32, cursor.y as i32)),
    };
    apply(&app, p)
}

#[tauri::command]
pub fn display_hud(app: AppHandle, mode: Mode) -> Result<(), String> {
    let mut p = *app.state::<Hud>().placement.lock().unwrap();
    p.mode = mode;
    apply(&app, p)?;
    if mode == Mode::Float && !std::env::args().any(|s| s == "--smoke-test") {
        app.get_webview_window("hud")
            .ok_or("无法找到悬浮窗")?
            .set_focus()
            .map_err(|_| "无法聚焦悬浮窗")?;
    }
    Ok(())
}

#[tauri::command]
pub fn set_rail_edge(app: AppHandle, edge: Edge) -> Result<(), String> {
    let mut p = *app.state::<Hud>().placement.lock().unwrap();
    p.mode = Mode::Rail;
    p.edge = edge;
    apply(&app, p)
}
fn apply(app: &AppHandle, p: Placement) -> Result<(), String> {
    let mode = p.mode;
    let window = app.get_webview_window("hud").ok_or("无法找到悬浮窗")?;
    let state = app.state::<Hud>();
    if mode == Mode::Hidden {
        window.hide().map_err(|_| "隐藏失败")?
    } else {
        let screen = p
            .monitor
            .and_then(|(x, y)| window.monitor_from_point(x as f64, y as f64).ok().flatten())
            .or_else(|| window.current_monitor().ok().flatten())
            .or_else(|| window.primary_monitor().ok().flatten())
            .ok_or("读取屏幕尺寸失败")?;
        let area = screen.work_area();
        let (size, pos) = placement(
            p,
            state.length.load(Ordering::Relaxed),
            (
                area.position.x,
                area.position.y,
                area.size.width,
                area.size.height,
            ),
            screen.scale_factor(),
        );
        window
            .set_size(size)
            .and_then(|_| window.set_position(pos))
            .and_then(|_| window.set_always_on_top(true))
            .map_err(|_| "无法调整悬浮窗")?;
        if !std::env::args().any(|s| s == "--smoke-test") {
            window.show().map_err(|_| "无法显示悬浮窗")?;
        }
    }
    persist(app, p)?;
    let _ = app.emit("hud-mode", mode);
    Ok(())
}
fn persist(app: &AppHandle, p: Placement) -> Result<(), String> {
    *app.state::<Hud>().placement.lock().unwrap() = p;
    let path = app.state::<Store>().db.clone();
    rusqlite::Connection::open(path)
        .and_then(|db| {
            db.execute(
                "INSERT OR REPLACE INTO desktop VALUES(1,?1)",
                [serde_json::to_string(&p).unwrap()],
            )
        })
        .map_err(|_| "保存悬浮窗偏好失败")?;
    Ok(())
}
#[tauri::command]
pub async fn open_main(app: AppHandle, settings: bool) -> Result<(), String> {
    let window = match app.get_webview_window("main") {
        Some(win) => win,
        None => {
            let cfg = app
                .config()
                .app
                .windows
                .iter()
                .find(|c| c.label == "main")
                .ok_or("找不到窗口配置")?;
            let mut builder =
                WebviewWindowBuilder::from_config(&app, cfg).map_err(|_| "窗口配置无效")?;
            if settings {
                builder = builder.initialization_script("window.openSettings=true;")
            }
            builder.build().map_err(|_| "无法打开主窗口")?
        }
    };
    window
        .unminimize()
        .and_then(|_| window.show())
        .and_then(|_| window.set_focus())
        .map_err(|_| "无法显示主窗口")?;
    if settings {
        let _ = window.emit("open-settings", ());
    }
    Ok(())
}
pub fn main_window(app: &AppHandle, settings: bool) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = open_main(handle, settings).await;
    });
}

#[tauri::command]
pub async fn hud_data(
    app: AppHandle,
    store: tauri::State<'_, Store>,
    days: i64,
) -> Result<serde_json::Value, String> {
    let path = store.db.clone();
    let status = store.status.lock().unwrap().clone();
    let placement = *app.state::<Hud>().placement.lock().unwrap();
    tauri::async_runtime::spawn_blocking(move || {
        summary(&path, days, &status, placement).map_err(|_| "暂时无法读取悬浮窗数据".to_owned())
    })
    .await
    .map_err(|_| "统计中断")?
}

fn summary(
    path: &std::path::Path,
    days: i64,
    status: &crate::collector::Status,
    placement: Placement,
) -> anyhow::Result<serde_json::Value> {
    anyhow::ensure!(matches!(days, 1 | 7 | 30));
    let mut db =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let tx = db.transaction()?;
    let cfg = ledger::load(&tx)?;
    let now = ledger::now();
    let quotas = ledger::read_quota(&tx, "codex")?;
    let quota_accounts = ledger::read_quotas(&tx, "codex")?;
    let mut stmt = tx.prepare(
        "SELECT agent,SUM(i+o+r+w),SUM(calls) FROM events WHERE at>=?1 AND at<?2 GROUP BY agent",
    )?;
    let totals = stmt
        .query_map([now - days * ledger::DAY, now], |row| {
            let agent: String = row.get(0)?;
            let tokens: i64 = row.get(1)?;
            let calls: i64 = row.get(2)?;
            Ok((agent, serde_json::json!({"tokens":tokens,"calls":calls})))
        })?
        .collect::<rusqlite::Result<std::collections::BTreeMap<_, _>>>()?;
    Ok(serde_json::json!({
        "sources":cfg.sources.keys().collect::<Vec<_>>(),"hidden":cfg.rail_hidden,"single_ring":cfg.single_ring,
        "legacy":cfg.sources.get("codex").is_some_and(|s|s.legacy),
        "quotas":quotas,"quota_accounts":quota_accounts,"totals":totals,"status":status,"size":placement.size,"edge":placement.edge,"agy_enabled":cfg.agy_enabled
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snap_and_style() {
        let mut cfg = ledger::Settings::default();
        assert_eq!(rail_length(&cfg), 414);
        cfg.rail_hidden
            .extend(["claude", "antigravity", "grok", "deepseek"].map(String::from));
        assert_eq!(rail_length(&cfg), 242);
        cfg.single_ring = true;
        assert_eq!(rail_length(&cfg), 102);
        for (x, y, edge) in [
            (5, 400, Edge::Left),
            (1910, 400, Edge::Right),
            (500, 1, Edge::Top),
            (500, 990, Edge::Bottom),
        ] {
            assert_eq!(Edge::nearest(x, y, 1920, 1000), edge);
            let (size, pos) = placement(
                Placement {
                    mode: Mode::Rail,
                    edge,
                    size: RailSize::Small,
                    along: 0.98,
                    monitor: None,
                },
                414,
                (0, 0, 1920, 1000),
                1.25,
            );
            assert!(
                pos.y >= 0
                    && pos.x >= 0
                    && pos.x + size.width as i32 <= 1920
                    && pos.y + size.height as i32 <= 1000
            );
            match edge {
                Edge::Left => assert_eq!(pos.x, 0),
                Edge::Top => assert_eq!(pos.y, 0),
                Edge::Bottom => assert_eq!(pos.y + size.height as i32, 1000),
                Edge::Right => assert_eq!(pos.x + size.width as i32, 1920),
            }
        }
    }

    #[test]
    fn resize_rail_without_moving_float() {
        let mut p: Placement =
            serde_json::from_str(r#"{"mode":"rail","edge":"right","along":0.5,"monitor":null}"#)
                .unwrap();
        assert_eq!(p.size, RailSize::Small);
        for (size, w, h) in [
            (RailSize::Small, 59, 311),
            (RailSize::Medium, 68, 362),
            (RailSize::Large, 78, 414),
        ] {
            p.size = size;
            let area = (0, 0, 1440, 900);
            let (actual, pos) = placement(p, 414, area, 1.);
            assert_eq!(actual, PhysicalSize::new(w, h));
            assert_eq!(pos.x + w as i32, 1440);
            let (horizontal, pos) = placement(
                Placement {
                    edge: Edge::Bottom,
                    ..p
                },
                414,
                area,
                1.,
            );
            assert_eq!(horizontal.width, h);
            assert_eq!(pos.y + horizontal.height as i32, 900);
            assert_eq!(
                placement(
                    Placement {
                        mode: Mode::Float,
                        ..p
                    },
                    414,
                    area,
                    1.
                )
                .0,
                PhysicalSize::new(
                    (352. * size.scale()).round() as u32,
                    (500. * size.scale()).round() as u32,
                )
            );
        }
    }

    #[test]
    fn right_edge_stays_on_monitor() {
        for s in [1., 1.25, 1.5, 2.] {
            for mode in [Mode::Rail, Mode::Float] {
                let (size, p) = placement(
                    Placement {
                        mode,
                        ..Default::default()
                    },
                    414,
                    (-1920, 36, 1920, 968),
                    s,
                );
                assert!(p.x >= -1920 && p.y >= 36);
                assert!(p.y + size.height as i32 <= 1004);
                assert!(p.x + size.width as i32 <= 0);
                if mode == Mode::Rail {
                    assert_eq!(p.x + size.width as i32, 0)
                }
            }
        }
    }
}
