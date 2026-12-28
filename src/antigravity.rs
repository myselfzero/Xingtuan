use crate::parser::{key, Event, Usage};
use anyhow::Result;
use prost::Message;
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

/// 只定义时间戳和用量子消息。其余字段由 prost 略过。
#[derive(Clone, PartialEq, Message)]
struct Step {
    #[prost(message, optional, tag = "1")]
    time: Option<Time>,
    #[prost(message, optional, tag = "9")]
    usage: Option<Meter>,
}
#[derive(Clone, PartialEq, Message)]
struct Time {
    #[prost(int64, tag = "1")]
    seconds: i64,
    #[prost(int32, tag = "2")]
    nanos: i32,
}
#[derive(Clone, PartialEq, Message)]
struct Meter {
    #[prost(uint32, tag = "1")]
    model: u32,
    #[prost(int64, tag = "2")]
    input: i64,
    #[prost(int64, tag = "3")]
    output: i64,
    #[prost(int64, tag = "4")]
    write: i64,
    #[prost(int64, tag = "5")]
    read: i64,
}

pub fn roots(path: &Path) -> Vec<PathBuf> {
    let nested: Vec<_> = ["antigravity", "antigravity-cli"]
        .into_iter()
        .map(|d| path.join(d).join("conversations"))
        .filter(|p| p.is_dir())
        .collect();
    if !nested.is_empty() || path.file_name().is_some_and(|n| n == ".gemini") {
        return nested;
    }
    let direct = path.join("conversations");
    if direct.is_dir() {
        vec![direct]
    } else {
        vec![path.to_owned()]
    }
}
pub fn detect(home: &Path) -> Option<PathBuf> {
    let root = home.join(".gemini");
    (!roots(&root).is_empty()).then_some(root)
}
fn model_name(code: u32) -> String {
    // 对照本地历史用量核实的型号。未知编号保留以供手动定价。
    match code {
        1532 | 1533 | 1535 => "gemini-4-neon".into(),
        1525 | 1528 => "gemini-4-hydrogen".into(),
        1530 => "gemini-4-hydrogen-tiered-high".into(),
        1427 => "gemini-4-carbon".into(),
        1556 | 1559 => "gemini-4-helium".into(),
        1402 => "claude-opus-5-5-high".into(),
        0 => "unknown".into(),
        n => format!("antigravity-model-{n}"),
    }
}

pub fn read(path: &Path, lower: i64, mut write: impl FnMut(Event) -> Result<()>) -> Result<()> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;")?;
    let mut query = db.prepare(
        "SELECT idx,metadata FROM steps WHERE step_type IN (15,23) AND metadata IS NOT NULL",
    )?;
    let mut rows = query.query([])?;
    let session = key(&path.file_stem().unwrap_or_default().to_string_lossy());
    let cli = path
        .ancestors()
        .any(|p| p.file_name().is_some_and(|n| n == "antigravity-cli"));
    while let Some(row) = rows.next()? {
        let Step {
            time: Some(time),
            usage: Some(usage),
        } = Step::decode(row.get_ref(1)?.as_blob()?)?
        else {
            continue;
        };
        let at = time
            .seconds
            .saturating_mul(1000)
            .saturating_add((time.nanos / 1000000) as i64);
        if at < lower {
            continue;
        }
        // output 已包含推理，不能再叠加字段 9。
        let u = Usage {
            input: usage.input,
            output: usage.output,
            read: usage.read,
            write: usage.write,
        };
        if !u.valid() {
            continue;
        }
        let index: i64 = row.get(0)?;
        write(Event {
            id: key(&format!("{session}:{index}")),
            session: session.clone(),
            account: "default".into(),
            provider: if cli {
                "antigravity-cli"
            } else {
                "antigravity"
            }
            .into(),
            model: model_name(usage.model),
            at,
            usage: u,
            calls: 1,
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::*;
    #[test]
    fn both_clients_and_live_wal() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join(".gemini");
        let t = now();
        let mut writers = Vec::new();
        for (dir, stem) in [("antigravity", "a"), ("antigravity-cli", "b")] {
            let folder = base.join(dir).join("conversations");
            std::fs::create_dir_all(&folder).unwrap();
            let path = folder.join(format!("{stem}.db"));
            let other = Connection::open(&path).unwrap();
            other.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE steps(idx integer primary key,step_type INTEGER,metadata BLOB);").unwrap();
            let payload = Step {
                time: Some(Time {
                    seconds: t / 1000,
                    nanos: 0,
                }),
                usage: Some(Meter {
                    model: 1535,
                    input: 10,
                    output: 7,
                    read: 12,
                    write: 0,
                }),
            }
            .encode_to_vec();
            other
                .execute("INSERT INTO steps VALUES(1,15,?1)", [payload])
                .unwrap();
            writers.push((other, path));
        }
        let source = Source {
            path: detect(tmp.path()).unwrap(),
            legacy: false,
        };
        let mut db = open(Path::new(":memory:")).unwrap();
        let mut cfg = Settings::default();
        cfg.sources.insert("antigravity".to_owned(), source.clone());
        save(&db, &cfg).unwrap();
        for p in files("antigravity", &source).unwrap() {
            ingest(&mut db, "antigravity", &source, &p, 0).unwrap();
        }
        let before = report(&db, 7, "antigravity", 0, t + 1).unwrap();
        assert_eq!((before.sum.tokens, before.session_count), (58, 2));
        let (writer, p) = &writers[0];
        writer
            .execute(
                "INSERT INTO steps SELECT 2,23,metadata FROM steps WHERE idx=1",
                [],
            )
            .unwrap();
        ingest(&mut db, "antigravity", &source, p, 0).unwrap();
        let after = report(&db, 7, "antigravity", 0, t + 1).unwrap();
        assert_eq!((after.sum.calls, after.sum.tokens), (3, 87));
        assert_eq!(after.models.len(), 2);
        assert_eq!(after.sum.unknown, 0);
    }
}
