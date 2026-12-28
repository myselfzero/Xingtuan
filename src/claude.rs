pub mod desktop;
use crate::limits::sample;
use anyhow::{anyhow, ensure, Result};
use serde::Deserialize;
use serde_json::{value::RawValue, Value};
use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use xingtuan::{
    ledger::now,
    parser::{merge_quota, Quota},
};

pub fn folder() -> PathBuf {
    PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default()).join("app.xingtuan.usage/claude")
}
fn settings() -> PathBuf {
    env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("USERPROFILE").unwrap_or_default()).join(".claude")
        })
        .join("settings.json")
}

fn parse(bytes: &[u8], at: i64) -> Result<Vec<Quota>> {
    #[derive(Deserialize)]
    struct Status {
        #[serde(default)]
        rate_limits: Value,
    }
    let input: Status = serde_json::from_slice(bytes)?;
    Ok([("five_hour", "5 小时额度"), ("seven_day", "每周额度")]
        .into_iter()
        .filter_map(|(key, title)| {
            let q = &input.rate_limits[key];
            let reset = q["resets_at"].as_i64()?.checked_mul(1000)?;
            if reset <= at {
                return None;
            }
            sample(title, 100. - q["used_percentage"].as_f64()?, reset, at)
        })
        .collect())
}
fn replace(path: &Path, content: &[u8]) -> Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, content)?;
    fs::rename(tmp, path)?;
    Ok(())
}
fn cached(dir: &Path) -> Vec<Quota> {
    fs::read(dir.join("usage.json"))
        .ok()
        .and_then(|s| serde_json::from_slice(&s).ok())
        .unwrap_or_default()
}
pub fn read(linked: bool, history: Option<&Path>, at: i64) -> (Vec<Quota>, bool) {
    let cli = if linked { cached(&folder()) } else { vec![] };
    let desktop = history.map(|p| desktop::read(p, at)).unwrap_or_default();
    choose(cli, desktop, at)
}

fn choose(mut cli: Vec<Quota>, desktop: Vec<Quota>, at: i64) -> (Vec<Quota>, bool) {
    cli.retain(|q| q.reset > at);
    let cli_time = cli.iter().map(|q| q.at).max();
    if let Some(q) = desktop.first() {
        if cli_time.is_none_or(|t| q.valid_until > at && q.at > t) {
            return (desktop, true);
        }
    }
    (cli, false)
}
fn receive(dir: &Path, bytes: &[u8], at: i64) -> Result<String> {
    let samples = parse(bytes, at)?;
    if samples.is_empty() {
        if !cached(dir).is_empty() {
            replace(&dir.join("usage.json"), b"[]")?;
        }
        return Ok("Claude Code".into());
    }
    let line = samples
        .iter()
        .map(|q| format!("{} {:.0}%", q.title.trim_end_matches("额度"), q.left))
        .collect::<Vec<_>>()
        .join(" · ");
    let mut current = cached(dir);
    current.retain(|q| q.reset > at);
    merge_quota(&mut current, samples);
    replace(&dir.join("usage.json"), &serde_json::to_vec(&current)?)?;
    Ok(format!("Claude Code · 剩余 {line}"))
}
pub fn status_line() {
    let mut bytes = Vec::new();
    if std::io::stdin()
        .take(2 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .is_ok()
    {
        if let Ok(line) = receive(&folder(), &bytes, now()) {
            let _ = writeln!(std::io::stdout(), "{line}");
        }
    }
}

#[derive(Deserialize)]
struct Config<'a> {
    #[serde(rename = "statusLine", borrow)]
    line: Option<&'a RawValue>,
}
fn entry(dir: &Path) -> Value {
    let exe = dir
        .join("XingtuanStatus.exe")
        .to_string_lossy()
        .replace('\\', "/");
    // Claude Code 在 Windows 上优先通过 Git Bash 执行，未安装时使用 PowerShell。
    let command = if exe.contains(' ') {
        format!("powershell.exe -NoProfile -NonInteractive -Command \"& '{exe}' --claude-status\"")
    } else {
        format!("{exe} --claude-status")
    };
    serde_json::json!({"type":"command","command":command})
}
fn matches(raw: &RawValue, dir: &Path) -> bool {
    serde_json::from_str::<Value>(raw.get()).is_ok_and(|v| v == entry(dir))
}
pub fn linked() -> bool {
    if !folder().join("XingtuanStatus.exe").is_file() {
        return false;
    }
    let Ok(src) = fs::read_to_string(settings()) else {
        return false;
    };
    serde_json::from_str::<Config>(src.trim_start_matches('\u{feff}'))
        .is_ok_and(|cfg| cfg.line.is_some_and(|v| matches(v, &folder())))
}

fn configure(path: &Path, dir: &Path, exe: &Path, enable: bool) -> Result<()> {
    ensure!(path.is_absolute() && dir.is_absolute(), "路径无效");
    let src = fs::read_to_string(path).or_else(|e| {
        if e.kind() == std::io::ErrorKind::NotFound && enable {
            Ok("{}".to_owned())
        } else {
            Err(e)
        }
    })?;
    let raw = src.trim_start_matches('\u{feff}');
    ensure!(raw.trim_start().starts_with('{'), "配置文件格式无效");
    let cfg: Config = serde_json::from_str(raw)?;
    let backup = dir.join("previous-statusLine.json");
    let receiver = dir.join("XingtuanStatus.exe");
    let mut out = src.clone();
    if enable {
        ensure!(
            !dir.to_string_lossy()
                .contains(['$', '`', '\'', '&', ';', '(', ')', '|', '<', '>']),
            "路径含 Shell 特殊字符"
        );
        fs::create_dir_all(dir)?;
        fs::copy(exe, &receiver)?;
        if cfg.line.is_some_and(|v| matches(v, dir)) {
            return Ok(());
        }
        let value = entry(dir).to_string();
        let previous = cfg.line.map_or("null", |l| l.get());
        ensure!(
            cfg.line.is_some() || !raw.contains("\"statusLine\""),
            "已有空状态栏配置"
        );
        replace(&backup, previous.as_bytes())?;
        if let Some(line) = cfg.line {
            // 仅替换顶层 statusLine 的原始字节范围，其他设置可能包含用户私密配置。
            let start = line.get().as_ptr() as usize - src.as_ptr() as usize;
            out.replace_range(start..start + previous.len(), &value);
        } else {
            let pos = src.rfind('}').ok_or_else(|| anyhow!("配置无效"))?;
            let sep = if src[..pos].trim_end().ends_with('{') {
                ""
            } else {
                ","
            };
            out.insert_str(pos, &format!("{sep}\n  \"statusLine\": {value}\n"));
        }
    } else {
        let line = cfg
            .line
            .filter(|l| matches(l, dir))
            .ok_or_else(|| anyhow!("设置已改变"))?;
        let previous = fs::read_to_string(backup)?;
        if previous.trim() == "null" {
            let start = line.get().as_ptr() as usize - src.as_ptr() as usize;
            let key = src[..start]
                .rfind("\"statusLine\"")
                .ok_or_else(|| anyhow!("配置无效"))?;
            let end = start + line.get().len();
            if let Some(before) = src[..key].trim_end().strip_suffix(',') {
                out.replace_range(before.len()..end, "");
            } else {
                let next = src[end..]
                    .trim_start()
                    .strip_prefix(',')
                    .map_or(end, |s| src.len() - s.len());
                out.replace_range(key..next, "");
            }
        } else {
            let start = line.get().as_ptr() as usize - src.as_ptr() as usize;
            out.replace_range(start..start + line.get().len(), &previous);
        }
    }
    serde_json::from_str::<Config>(out.trim_start_matches('\u{feff}'))?;
    replace(path, out.as_bytes())
}

pub fn connect(enable: bool) -> Result<()> {
    configure(&settings(), &folder(), &env::current_exe()?, enable)
}

#[tauri::command]
pub fn claude_link(
    enable: bool,
    store: tauri::State<crate::collector::Store>,
) -> Result<(), String> {
    connect(enable).map_err(|_| "未能修改 Claude Code 状态栏，请检查 settings.json 与文件权限")?;
    store
        .tx
        .send(crate::collector::Action::Claude)
        .map_err(|_| "统计服务未启动".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn latest_live_source_wins_without_crossing_windows() {
        let cli = sample("5 小时额度", 35., 5000, 2000).unwrap();
        let mut desk = sample("每周额度", 44., 0, 3000).unwrap();
        desk.valid_until = 4000;
        let (q, is_desktop) = choose(vec![cli.clone()], vec![desk.clone()], 3100);
        assert!(is_desktop);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].left, 44.);
        assert!(!choose(vec![cli.clone()], vec![desk.clone()], 4200).1);
        desk.at = 1000;
        assert!(!choose(vec![cli.clone()], vec![desk.clone()], 3200).1);
        assert!(choose(vec![cli], vec![desk], 5100).1);
    }
    #[test]
    fn only_saves_numeric_samples() {
        let t = tempfile::tempdir().unwrap();
        let line=receive(t.path(),br#"{"secret":"private","rate_limits":{"five_hour":{"used_percentage":90.5,"resets_at":120},"seven_day":{"used_percentage":50,"resets_at":240}}}"#,1000).unwrap();
        assert!(line.contains("50%"));
        let samples = cached(t.path());
        assert_eq!(samples[0].left, 9.5);
        assert_eq!(samples[1].reset, 240000);
        assert!(!fs::read_to_string(t.path().join("usage.json"))
            .unwrap()
            .contains("private"));
        receive(
            t.path(),
            br#"{"rate_limits":{"five_hour":{"used_percentage":95,"resets_at":120}}}"#,
            2000,
        )
        .unwrap();
        let samples = cached(t.path());
        assert_eq!(samples[0].change, -4.5);
        assert_eq!(samples[1].left, 50.);
        assert!(parse(
            br#"{"rate_limits":{"five_hour":{"used_percentage":-1,"resets_at":1}}}"#,
            0
        )
        .unwrap()
        .is_empty());
        assert!(parse(b"{}", 1000).unwrap().is_empty());
        receive(t.path(), b"{}", 3000).unwrap();
        assert!(cached(t.path()).is_empty());
    }
    #[test]
    fn status_link_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("app");
        let path = tmp.path().join("settings.json");
        let exe = tmp.path().join("program");
        fs::write(&exe, "test").unwrap();
        for raw in [
            r#"{"other":2,"statusLine": { "type":"command","command":"other" }, "env":{"a":"s"}}"#,
            r#"{"other":2}"#,
            "{}",
        ] {
            fs::write(&path, raw).unwrap();
            configure(&path, &dir, &exe, true).unwrap();
            let src = fs::read_to_string(&path).unwrap();
            assert!(src.contains("--claude-status"));
            assert!(!src.contains("\"command\":\"other\""));
            configure(&path, &dir, &exe, false).unwrap();
            let restored = fs::read_to_string(&path).unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&restored).unwrap(),
                serde_json::from_str::<Value>(raw).unwrap()
            );
            if raw.contains("env") {
                assert_eq!(raw, restored)
            }
        }
    }
}
