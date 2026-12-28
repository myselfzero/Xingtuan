use crate::limits::sample;
use serde::Deserialize;
use std::{
    env, fs,
    path::{Path, PathBuf},
};
use xingtuan::parser::Quota;

pub const FILE: &str = "plan-usage-history.json";

pub fn discover() -> Option<PathBuf> {
    let mut paths = vec![];
    if let Some(local) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let root = local.join("Claude-Data");
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|ty| ty.is_dir())
                    && entry
                        .file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .starts_with("claude_")
                {
                    paths.push(entry.path().join(FILE));
                }
            }
        }
        paths.push(local.join("Claude").join(FILE));
    }
    if let Some(roaming) = env::var_os("APPDATA") {
        paths.push(PathBuf::from(roaming).join("Claude").join(FILE));
    }
    paths
        .into_iter()
        .filter(|p| p.is_absolute() && p.is_file())
        .max_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
}

#[derive(Deserialize)]
struct History {
    version: u32,
    samples: Vec<Point>,
}
#[derive(Deserialize)]
struct Point {
    t: i64,
    u: Used,
}
#[derive(Deserialize)]
struct Used {
    fh: Option<f64>,
    sd: Option<f64>,
}

fn parse(data: &[u8], now: i64) -> Vec<Quota> {
    let Ok(History {
        version: 2,
        samples,
    }) = serde_json::from_slice(data)
    else {
        return vec![];
    };
    // 同一行属于同一组织。只使用最新一行，避免跨组织、跨时间拼接额度。
    let Some(point) = samples
        .into_iter()
        .filter(|p| p.t > 0 && p.t <= now)
        .max_by_key(|p| p.t)
    else {
        return vec![];
    };
    [("5 小时额度", point.u.fh), ("每周额度", point.u.sd)]
        .into_iter()
        .filter_map(|(title, used)| {
            let mut q = sample(title, 100. - used?, 0, point.t)?;
            // 桌面版通常每 15 分钟采样。四个采样周期没有新数据时不再当作当前额度。
            q.valid_until = point.t + 3_600_000;
            Some(q)
        })
        .collect()
}

pub fn read(path: &Path, now: i64) -> Vec<Quota> {
    fs::read(path)
        .map(|bytes| parse(&bytes, now))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn used_to_remaining_without_fabricating_reset() {
        let q=parse(br#"{"version":2,"samples":[{"t":900,"org":"x","u":{"fh":19,"sd":44}},{"t":800,"org":"x","u":{"fh":0,"sd":0}}]}"#,1000);
        assert_eq!((q[0].left, q[1].left), (81., 56.));
        assert_eq!((q[0].at, q[1].reset, q[0].valid_until), (900, 0, 3_600_900));
    }
    #[test]
    fn no_mixing_between_accounts_or_missing_windows() {
        let q=parse(br#"{"version":2,"samples":[{"t":800,"org":"x","u":{"fh":0,"sd":20}},{"t":900,"org":"y","u":{"fh":100}},{"t":1200,"u":{"sd":80}}]}"#,1000);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].left, 0.);
        assert!(parse(
            br#"{"version":2,"samples":[{"t":800,"u":{"fh":-1,"sd":101}}]}"#,
            1000
        )
        .is_empty());
        assert!(parse(
            br#"{"version":3,"samples":[{"t":800,"u":{"fh":10}}]}"#,
            1000
        )
        .is_empty());
        assert!(parse(b"{", 1000).is_empty());
    }
}
