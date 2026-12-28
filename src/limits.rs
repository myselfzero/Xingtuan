use crate::claude;
use anyhow::{ensure, Result};
use serde::Serialize;
use serde_json::Value;
use std::{
    env,
    io::Read,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager, State};
use xingtuan::{
    ledger::{now, Settings},
    parser::{merge_quota, Quota},
};

#[derive(Serialize, Clone, Debug)]
pub struct Group {
    name: String,
    samples: Vec<Quota>,
}
#[derive(Default, Serialize, Clone)]
pub struct Limits {
    agy: Vec<Group>,
    agy_note: &'static str,
    agy_desktop: bool,
    agy_cli: bool,
    claude: Vec<Quota>,
    desktop: bool,
    linked: bool,
    #[serde(skip)]
    enabled: bool,
    #[serde(skip)]
    busy: bool,
    #[serde(skip)]
    last: Option<Instant>,
}

#[tauri::command]
pub fn quota_state(state: State<Mutex<Limits>>) -> Limits {
    let mut state = state.lock().unwrap();
    state.agy_desktop = antigravity_desktop();
    state.agy_cli = agy_path().is_some();
    state.clone()
}

fn agy_path() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    for key in ["AGY_PATH", "ANTIGRAVITY_CLI_PATH"] {
        if let Some(path) = env::var_os(key) {
            candidates.push(PathBuf::from(path));
        }
    }
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path) {
            candidates.push(dir.join("agy.exe"));
        }
    }
    for (key, sub) in [
        ("LOCALAPPDATA", "agy/bin/agy.exe"),
        ("USERPROFILE", ".local/bin/agy.exe"),
        ("APPDATA", "npm/agy.exe"),
        ("LOCALAPPDATA", "Programs/Antigravity CLI/agy.exe"),
        ("LOCALAPPDATA", "Programs/Antigravity/bin/agy.exe"),
        ("ProgramFiles", "Antigravity/bin/agy.exe"),
    ] {
        if let Some(root) = env::var_os(key) {
            candidates.push(PathBuf::from(root).join(sub));
        }
    }
    candidates
        .into_iter()
        .find(|p| p.is_absolute() && p.is_file())
}

fn antigravity_desktop() -> bool {
    [
        ("LOCALAPPDATA", "Programs/antigravity/Antigravity.exe"),
        ("LOCALAPPDATA", "Programs/Antigravity/Antigravity.exe"),
        ("ProgramFiles", "Antigravity/Antigravity.exe"),
    ]
    .into_iter()
    .filter_map(|(key, sub)| Some(PathBuf::from(env::var_os(key)?).join(sub)))
    .any(|p| p.is_file())
}

pub fn sample(title: &str, left: f64, reset: i64, at: i64) -> Option<Quota> {
    (0.0..=100.).contains(&left).then(|| Quota {
        title: title.into(),
        left,
        reset,
        valid_until: 0,
        at,
        change: 0.,
        changed_at: 0,
    })
}

fn agy_groups(bytes: &[u8], at: i64) -> Result<Vec<Group>> {
    let value: Value = serde_json::from_slice(bytes)?;
    let groups = value["command"]["data"]["groups"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("缺少额度组"))?;
    let mut result = Vec::new();
    for (index, g) in groups.iter().enumerate() {
        let desc = g["description"].as_str().unwrap_or("");
        let name = if desc.contains("Gemini") {
            "Gemini".to_string()
        } else if desc.contains("Claude") {
            "Claude".to_string()
        } else {
            format!("模型组 {}", index + 1)
        };
        let samples: Vec<_> = g["buckets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|b| {
                let title = match b["window"].as_str()? {
                    "5h" => "5 小时额度",
                    "weekly" => "每周额度",
                    _ => return None,
                };
                let reset = if b["reset_time"].is_null() {
                    0
                } else {
                    chrono::DateTime::parse_from_rfc3339(b["reset_time"].as_str()?)
                        .ok()?
                        .timestamp_millis()
                };
                sample(title, b["remaining_fraction"].as_f64()? * 100., reset, at)
            })
            .collect();
        if !samples.is_empty() {
            result.push(Group { name, samples })
        }
    }
    ensure!(!result.is_empty(), "无有效额度");
    Ok(result)
}

fn agy_usage(exe: PathBuf) -> Result<Vec<Group>> {
    let mut child = Command::new(exe)
        .args(["usage", "--json"])
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    // 持续读取管道，避免 CLI 输出填满缓冲区后无法退出。
    let stdout = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        stdout.take(1024 * 1024).read_to_end(&mut buf).map(|_| buf)
    });
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "查询失败");
            break;
        }
        if start.elapsed() > Duration::from_secs(25) {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("查询超时")
        }
        thread::sleep(Duration::from_millis(100));
    }
    let bytes = reader.join().map_err(|_| anyhow::anyhow!("读取中断"))??;
    agy_groups(&bytes, now())
}

pub fn read_claude(app: &AppHandle, cfg: &Settings) {
    let state = app.state::<Mutex<Limits>>();
    let linked = claude::linked();
    let mut s = state.lock().unwrap();
    s.update_claude(cfg, linked);
}

impl Limits {
    fn update_claude(&mut self, cfg: &Settings, linked: bool) {
        self.linked = linked;
        (self.claude, self.desktop) = if let Some(source) = cfg.sources.get("claude") {
            let history = if source.path.ends_with(claude::desktop::FILE) {
                Some(source.path.clone())
            } else {
                claude::desktop::discover()
            };
            claude::read(linked, history.as_deref(), now())
        } else {
            (vec![], false)
        };
    }
}

pub fn refresh(app: &AppHandle, cfg: &Settings, manual: bool) {
    read_claude(app, cfg);
    let state = app.state::<Mutex<Limits>>();
    let mut s = state.lock().unwrap();
    s.agy_desktop = antigravity_desktop();
    s.agy_cli = agy_path().is_some();
    s.enabled = cfg.agy_enabled && cfg.sources.contains_key("antigravity");
    if !s.enabled {
        s.agy.clear();
        s.agy_note = "未开启官方查询";
        s.last = None;
        return;
    }
    if s.busy
        || s.last
            .is_some_and(|t| t.elapsed().as_secs() < if manual { 10 } else { 290 })
    {
        return;
    }
    let Some(path) = agy_path() else {
        s.agy_note = if s.agy_desktop {
            "已检测到桌面版，但未安装官方 agy 命令行。星团只显示本机记录"
        } else {
            "未找到官方 agy 命令行。星团只显示本机记录"
        };
        return;
    };
    s.busy = true;
    s.agy_note = "正在查询额度…";
    s.last = Some(Instant::now());
    let app = app.clone();
    thread::spawn(move || {
        let result = agy_usage(path);
        let state = app.state::<Mutex<Limits>>();
        let mut s = state.lock().unwrap();
        s.busy = false;
        if !s.enabled {
            return;
        }
        if let Ok(mut groups) = result {
            for g in &mut groups {
                if let Some(old) = s.agy.iter().find(|o| o.name == g.name) {
                    let mut prev = old.samples.clone();
                    prev.retain(|p| g.samples.iter().any(|q| p.title == q.title));
                    merge_quota(&mut prev, std::mem::take(&mut g.samples));
                    g.samples = prev;
                }
            }
            s.agy = groups;
            s.agy_note = "";
        } else {
            s.agy_note = if s.agy.is_empty() {
                "查询失败，请检查登录"
            } else {
                "更新失败 · 上次采样"
            };
        }
        drop(s);
        let _ = app.emit("limits-changed", ());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires permission to query the signed-in Antigravity CLI"]
    fn local_approved_agy() {
        if env::var_os("XINGTUAN_AGY_QA").is_none() {
            return;
        }
        let groups = agy_usage(agy_path().unwrap()).unwrap();
        assert!(!groups.is_empty());
        std::fs::write("target/agy-qa.json", serde_json::to_vec(&groups).unwrap()).unwrap();
    }

    #[test]
    #[ignore = "requires permission to read local Claude desktop usage and the app's source settings"]
    fn local_desktop() {
        let path = claude::folder().parent().unwrap().join("statistics.sqlite");
        let db =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let mut cfg = xingtuan::ledger::load(&db).unwrap();
        let mut state = Limits::default();
        state.update_claude(&cfg, claude::linked());
        assert_eq!(state.claude.len(), 2);
        assert!(state.desktop);
        if env::var_os("XINGTUAN_QA").is_some() {
            std::fs::write("target/claude-qa.json", serde_json::to_vec(&state).unwrap()).unwrap();
        }
        state.update_claude(&cfg, false);
        assert!(state.desktop);
        assert_eq!(state.claude.len(), 2);
        cfg.sources.remove("claude");
        state.update_claude(&cfg, true);
        assert!(!state.desktop && state.claude.is_empty());
    }

    #[test]
    fn independent_groups_and_missing_reset() {
        let data = serde_json::json!({"command":{"data":{"groups":[
            {"description":"Models within this group Gemini","buckets":[
                {"window":"weekly","remaining_fraction":0.0,"reset_time":"2027-01-03T01:56:14Z"},
                {"window":"5h","remaining_fraction":0.125},{"window":"daily","remaining_fraction":1.0}]},
            {"description":"Claude Opus","buckets":[{"window":"weekly","remaining_fraction":1.0},
                {"window":"5h","remaining_fraction":7.0}]}
        ]}}});
        let groups = agy_groups(&serde_json::to_vec(&data).unwrap(), 42).unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].samples.len(), 2);
        assert_eq!(groups[0].samples[0].left, 0.);
        assert!(groups[0].samples[0].reset > 42);
        assert_eq!(groups[0].samples[1].left, 12.5);
        assert_eq!(groups[1].name, "Claude");
        assert_eq!(groups[1].samples.len(), 1);
        assert_eq!(groups[1].samples[0].reset, 0);
        assert!(agy_groups(b"{}", 42).is_err());
    }
}
