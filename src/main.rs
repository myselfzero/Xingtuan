#![windows_subsystem = "windows"]

mod claude;
mod collector;
mod hud;
mod limits;
use collector::{Action, Store};
use std::{collections::BTreeMap, env, path::PathBuf, sync::mpsc};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, State,
};
use tauri_plugin_autostart::ManagerExt;
use xingtuan::{
    ledger::{self, Report, Settings},
    parser::{name, AGENTS},
    prices,
};

fn detect() -> BTreeMap<String, PathBuf> {
    let home = env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default();
    let mut found = BTreeMap::new();
    for (a, var, folder, sub) in [
        ("codex", "CODEX_HOME", ".codex", "sessions"),
        ("claude", "CLAUDE_CONFIG_DIR", ".claude", "projects"),
        ("deepseek", "DSH_HOME", ".dsh", "sessions"),
        ("grok", "GROK_HOME", ".grok", "sessions"),
        (
            "antigravity",
            "ANTIGRAVITY_HOME",
            ".gemini/antigravity",
            "usage",
        ),
    ] {
        let normal = home.join(folder).join(sub);
        let configured = env::var_os(var).map(PathBuf::from).map(|p| p.join(sub));
        if let Some(path) = configured
            .into_iter()
            .chain([normal])
            .find(|p| p.is_absolute() && p.is_dir())
        {
            found.insert(a.into(), path);
        }
    }
    if let Some(path) = claude::desktop::discover() {
        found.entry("claude".into()).or_insert(path);
    }
    if let Some(path) = xingtuan::antigravity::detect(&home) {
        found.insert("antigravity".into(), path);
    }
    if let Some(p) = env::var_os("LOCALAPPDATA") {
        let path = PathBuf::from(p).join("app.agenthud.windows/ingestion.sqlite");
        if path.is_file() {
            found.insert("legacy".into(), path);
        }
    }
    found
}
#[tauri::command]
fn discover() -> BTreeMap<String, PathBuf> {
    detect()
}
#[tauri::command]
fn init_state(app: AppHandle, store: State<Store>) -> Result<serde_json::Value, String> {
    let cfg = rusqlite::Connection::open(&store.db).map_err(|_| "无法打开统计库")?;
    let settings = ledger::load(&cfg).map_err(|_| "无法读取设置")?;
    let status = store.status.lock().unwrap().clone();
    Ok(
        serde_json::json!({"settings":settings,"status":status,"hud":hud::mode(&app),"size":hud::size(&app),"found":detect(),"rates":prices::defaults(),"autostart":app.autolaunch().is_enabled().ok()}),
    )
}
#[tauri::command]
async fn snapshot(
    store: State<'_, Store>,
    days: i64,
    filter: String,
    offset: usize,
) -> Result<Report, String> {
    let path = store.db.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut db =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|_| "无法读取统计库")?;
        let tx = db.transaction().map_err(|_| "统计库暂时忙碌")?;
        ledger::report(&tx, days, &filter, offset, ledger::now())
            .map_err(|_| "无法读取用量，请刷新".into())
    })
    .await
    .map_err(|_| "读取失败")?
}
#[tauri::command]
async fn configure(app: AppHandle, store: State<'_, Store>, cfg: Settings) -> Result<(), String> {
    for (a, s) in &cfg.sources {
        if !AGENTS.contains(&a.as_str()) || !s.path.is_absolute() {
            return Err("请重新选择来源目录".into());
        }
        if s.legacy && s.path.file_name().is_none_or(|n| n != "ingestion.sqlite") {
            return Err("请选择原版用量数据库".into());
        }
    }
    if cfg
        .rates
        .iter()
        .any(|(k, r)| name(k) != *k || !r.valid() || k == "unknown")
    {
        return Err("请检查模型名和单价".into());
    }
    let length = hud::rail_length(&cfg);
    let (tx, rx) = mpsc::channel();
    store
        .tx
        .send(Action::Save(cfg, tx))
        .map_err(|_| "统计服务未启动")?;
    tauri::async_runtime::spawn_blocking(move || rx.recv().map_err(|_| "保存中断".to_string())?)
        .await
        .map_err(|_| "保存失败")??;
    let changed = app
        .state::<hud::Hud>()
        .length
        .swap(length, std::sync::atomic::Ordering::Relaxed)
        != length;
    if changed && hud::mode(&app) == hud::Mode::Rail {
        hud::display_hud(app, hud::Mode::Rail)?;
    }
    Ok(())
}
#[tauri::command]
fn refresh(store: State<Store>) -> Result<(), String> {
    store
        .tx
        .send(Action::Scan)
        .map_err(|_| "统计服务未启动".into())
}
#[tauri::command]
async fn select_path(file: bool) -> Option<PathBuf> {
    let dialog = rfd::AsyncFileDialog::new();
    let picked = if file {
        dialog
            .set_title("选择含时间和用量的记录文件")
            .add_filter("用量记录", &["json", "jsonl", "zstd", "zst", "db"])
            .pick_file()
            .await
    } else {
        dialog
            .set_title("选择会话日志或用量文件所在的文件夹")
            .pick_folder()
            .await
    };
    picked.map(|v| v.path().to_owned())
}
#[tauri::command]
fn startup(app: AppHandle, enable: bool) -> Result<(), String> {
    let a = app.autolaunch();
    (if enable { a.enable() } else { a.disable() }).map_err(|_| "无法更改开机启动设置".into())
}
fn show(app: &AppHandle) {
    if hud::mode(app) == hud::Mode::Hidden {
        let _ = hud::display_hud(app.clone(), hud::Mode::Float);
    } else {
        hud::main_window(app, false);
    }
}
fn tray(app: &tauri::App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "show", "打开星团", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出星团", true, None::<&str>)?;
    let float = MenuItem::with_id(app, "float", "显示额度悬浮窗", true, None::<&str>)?;
    let rail = MenuItem::with_id(app, "rail", "收为贴边侧栏", true, None::<&str>)?;
    let hide = MenuItem::with_id(app, "hide", "隐藏悬浮窗", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "数据设置", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&float, &rail, &hide, &open, &settings, &quit])?;
    TrayIconBuilder::new()
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("星团 · 本机用量")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "show" => hud::main_window(app, false),
            "settings" => hud::main_window(app, true),
            "float" | "rail" | "hide" => {
                let mode = match e.id.as_ref() {
                    "float" => hud::Mode::Float,
                    "rail" => hud::Mode::Rail,
                    _ => hud::Mode::Hidden,
                };
                let _ = hud::display_hud(app.clone(), mode);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if matches!(
                e,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                show(tray.app_handle())
            }
        })
        .build(app)?;
    Ok(())
}
fn main() {
    match env::args().nth(1).as_deref() {
        Some("--claude-status") => return claude::status_line(),
        Some("--connect-claude") => std::process::exit(i32::from(claude::connect(true).is_err())),
        Some("--restore-claude") => std::process::exit(i32::from(claude::connect(false).is_err())),
        _ => {}
    }
    let smoke = env::args().any(|s| s == "--smoke-test");
    let mut builder = tauri::Builder::default();
    if !smoke {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)));
    }
    let result = builder
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name("Xingtuan")
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            init_state,
            snapshot,
            configure,
            refresh,
            select_path,
            startup,
            discover,
            hud::open_main,
            hud::display_hud,
            hud::drag_rail,
            hud::hud_data,
            hud::set_size,
            hud::set_rail_edge,
            limits::quota_state,
            claude::claude_link,
            ready
        ])
        .setup(move |app| {
            let dir = if smoke {
                env::temp_dir().join(format!("Xingtuan-check-{}", std::process::id()))
            } else {
                app.path().app_local_data_dir()?
            };
            std::fs::create_dir_all(&dir)?;
            let path = dir.join("statistics.sqlite");
            let db = ledger::open(&path)?;
            let mut cfg = ledger::load(&db)?;
            if !smoke {
                let found = detect();
                let documents = app.path().document_dir().ok();
                let default_documents = app
                    .path()
                    .home_dir()
                    .ok()
                    .map(|home| home.join("Documents"));
                let wrong_folder = cfg.sources.get("antigravity").is_some_and(|s| {
                    !s.legacy
                        && (Some(&s.path) == documents.as_ref()
                            || Some(&s.path) == default_documents.as_ref())
                }) && !db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM events WHERE agent='antigravity')",
                    [],
                    |r| r.get::<_, bool>(0),
                )?;
                if wrong_folder && found.contains_key("antigravity") {
                    cfg.sources.remove("antigravity");
                }
                if ledger::auto_connect(&mut cfg, &found) {
                    ledger::save(&db, &cfg)?
                }
            }
            let state = hud::restore(&db, &cfg)?;
            let mode = state.placement.lock().unwrap().mode;
            app.manage(state);
            app.manage(std::sync::Mutex::<limits::Limits>::default());
            app.manage(collector::start(app.handle().clone(), path, db, cfg));
            tray(app)?;
            if smoke {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(15));
                    handle.exit(2)
                });
            } else if mode == hud::Mode::Hidden
                || hud::display_hud(app.handle().clone(), mode).is_err()
            {
                hud::main_window(app.handle(), false)
            }
            Ok(())
        })
        .on_window_event(|window, e| {
            if window.label() == "hud" {
                match e {
                    tauri::WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        let _ = hud::display_hud(window.app_handle().clone(), hud::Mode::Rail);
                    }
                    tauri::WindowEvent::Focused(false)
                        if hud::mode(window.app_handle()) == hud::Mode::Float =>
                    {
                        let _ = hud::display_hud(window.app_handle().clone(), hud::Mode::Rail);
                    }
                    _ => {}
                }
            }
        })
        .run(tauri::generate_context!());
    if result.is_err() && smoke {
        std::process::exit(3)
    }
    if result.is_err() {
        rfd::MessageDialog::new()
            .set_title("星团无法启动")
            .set_description("请检查系统 WebView2 运行时、磁盘空间和本地数据目录。")
            .show();
    }
}
#[tauri::command]
async fn ready(app: AppHandle, window: tauri::WebviewWindow) {
    if env::args().any(|s| s == "--smoke-test") {
        if window.label() == "hud" {
            if !window.is_always_on_top().unwrap_or(false) {
                app.exit(4);
                return;
            }
            for (mode, size, expected) in [
                (hud::Mode::Rail, hud::RailSize::Small, 58.5),
                (hud::Mode::Rail, hud::RailSize::Medium, 68.25),
                (hud::Mode::Rail, hud::RailSize::Large, 78.),
                (hud::Mode::Float, hud::RailSize::Small, 264.),
            ] {
                if hud::set_size(app.clone(), size).is_err() {
                    app.exit(8);
                    return;
                }
                if hud::display_hud(app.clone(), mode).is_err() {
                    app.exit(6);
                    return;
                }
                let width = window
                    .inner_size()
                    .unwrap()
                    .to_logical::<f64>(window.scale_factor().unwrap())
                    .width;
                if (width - expected).abs() > 1. {
                    app.exit(7);
                    return;
                }
            }
            let main = app
                .config()
                .app
                .windows
                .iter()
                .find(|c| c.label == "main")
                .unwrap();
            if tauri::WebviewWindowBuilder::from_config(&app, main)
                .and_then(|builder| builder.build())
                .is_err()
            {
                app.exit(5)
            }
        } else {
            app.exit(0)
        }
    }
}
