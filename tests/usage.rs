use serde_json::json;
use std::{fs, io::Write, path::PathBuf, time::Instant};
use xingtuan::{ledger::*, parser::*, prices::*};

fn src(path: PathBuf) -> Source {
    Source {
        path,
        legacy: false,
    }
}
fn configured(a: &str, s: Source) -> rusqlite::Connection {
    let db = open(std::path::Path::new(":memory:")).unwrap();
    let mut cfg = Settings::default();
    cfg.sources.insert(a.into(), s);
    save(&db, &cfg).unwrap();
    db
}
#[test]
fn incremental() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("rollout-s.jsonl");
    let s = src(f.clone());
    let mut db = configured("codex", s.clone());
    let t = now();
    let usage = |n| json!({"timestamp":t,"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":n},"last_token_usage":{"input_tokens":90,"cached_input_tokens":40,"output_tokens":10}},"rate_limits":{"primary":{"used_percent":30,"window_minutes":300,"resets_at":t+DAY}}}});
    let next = usage(200).to_string();
    fs::write(
        &f,
        format!(
            "{}\n{}\n{}\n{}",
            json!({"type":"turn_context","payload":{"model":"gpt-5.4"}}),
            usage(100),
            usage(100),
            &next[..10]
        ),
    )
    .unwrap();
    assert_eq!(ingest(&mut db, "codex", &s, &f, 0).unwrap().count, 1);
    assert!(!ingest(&mut db, "codex", &s, &f, 0).unwrap().changed);
    writeln!(
        fs::OpenOptions::new().append(true).open(&f).unwrap(),
        "{}",
        &next[10..]
    )
    .unwrap();
    assert_eq!(ingest(&mut db, "codex", &s, &f, 0).unwrap().count, 1);
    let r = report(&db, 1, "", 0, t + 1).unwrap();
    assert_eq!(r.sum.tokens, 200);
    assert_eq!(r.quotas[0].left, 70.);
    assert_eq!(r.sum.usage.input, 100);
    assert_eq!(r.sum.usage.read, 80);
    assert_eq!(r.series[23].calls, 2);
    assert_eq!(r.session_count, 1);
    assert_eq!(report(&db, 1, "", 0, t + DAY + 1).unwrap().sum.tokens, 0);
    assert_eq!(
        report(&db, 7, "codex", 0, t + DAY + 1).unwrap().sum.tokens,
        200
    );
    assert_eq!(
        report(&db, 30, "deepseek", 0, t + DAY + 1)
            .unwrap()
            .sum
            .tokens,
        0
    );
    assert!(report(&db, 2, "", 0, t).is_err());
    clear(&db, "codex").unwrap();
    assert!(read_quota(&db, "codex").unwrap().is_empty());
    assert!(report(&db, 7, "", 0, t + 1).unwrap().sessions.is_empty());
}

#[test]
fn codex_accounts_keep_separate_usage_and_quota_reset() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("rollout-accounts.jsonl");
    let source = src(f.clone());
    let mut db = configured("codex", source.clone());
    let t = now();
    let account = |id: &str, total: i64| {
        vec![
            json!({"type":"session_meta","payload":{"id":format!("session-{id}"),"creator_account_id":id}}),
            json!({"timestamp":t,"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":total},"last_token_usage":{"input_tokens":10,"output_tokens":5}},"rate_limits":{"primary":{"used_percent":20,"window_minutes":300,"resets_at":t+DAY}}}}),
        ]
    };
    let mut rows = account("acct-one", 15);
    rows.extend(account("acct-two", 30));
    fs::write(
        &f,
        rows.into_iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )
    .unwrap();
    ingest(&mut db, "codex", &source, &f, 0).unwrap();
    let report = report(&db, 7, "codex", 0, t + 1).unwrap();
    assert_eq!(report.account_totals.len(), 2);
    assert_eq!(report.quota_accounts.len(), 2);
    assert!(report
        .quota_accounts
        .iter()
        .all(|q| q.samples[0].reset == t + DAY));
}

#[test]
fn deepseek_packed() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("session.v1.jsonl.zstd");
    let s = src(f.clone());
    let mut db = configured("deepseek", s.clone());
    let b = json!({"type":"assistant/message","time":now()-2*DAY,"seq":9,"data":{"model":"deepseek-v4-flash","provider":"deepseek-official","usage":{"inputTokens":2,"outputTokens":3,"cacheReadTokens":200}}});
    fs::write(&f, zstd::encode_all(b.to_string().as_bytes(), 1).unwrap()).unwrap();
    ingest(&mut db, "deepseek", &s, &f, 0).unwrap();
    for days in [1, 7, 30, 7, 1, 7] {
        let r = report(&db, days, "deepseek", 0, now()).unwrap();
        if days > 1 {
            assert_eq!(r.sum.tokens, 205);
            assert!(r.sum.cny > 0.);
            assert_eq!(r.models[0].provider, "deepseek-official");
        } else {
            assert_eq!(r.sum.tokens, 0)
        }
    }
}
#[test]
fn claude_dedup() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("session.jsonl");
    let s = src(f.clone());
    let mut db = configured("claude", s.clone());
    let b = json!({"type":"assistant","timestamp":now()-1,"sessionId":"private session","message":{"id":"a","model":"claude-sonnet-4-6","usage":{"input_tokens":1,"cache_read_input_tokens":2,"cache_creation_input_tokens":3,"output_tokens":4}}});
    fs::write(&f, format!("{b}\n{b}\n")).unwrap();
    ingest(&mut db, "claude", &s, &f, 0).unwrap();
    let r = report(&db, 7, "", 0, now()).unwrap();
    assert_eq!(r.sum.tokens, 10);
    assert_eq!(r.sum.calls, 1);
    assert_ne!(r.sessions[0].id, "private session");
    assert!(r.sum.usd > 0.);
}
#[test]
fn imports() {
    for (a, b) in [
        (
            "grok",
            json!({"created":now()-1000,"usage":{"prompt_tokens":9,"total_tokens":11,"prompt_tokens_details":{"cached_tokens":3}}}),
        ),
        (
            "antigravity",
            json!({"timestamp":now()-1000,"usageMetadata":{"promptTokenCount":9,"cachedContentTokenCount":3,"totalTokenCount":11}}),
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("usage.json");
        let s = src(f.clone());
        let mut db = configured(a, s.clone());
        fs::write(&f, b.to_string()).unwrap();
        ingest(&mut db, a, &s, &f, 0).unwrap();
        let r = report(&db, 30, "", 0, now()).unwrap();
        assert_eq!(r.sum.unknown, 11);
        assert_eq!(r.sum.usage.read, 3);
        assert_eq!(r.sum.usage.output, 2);
    }
}
#[test]
fn price_override() {
    let mut custom = Rates::new();
    let mut r = defaults()["deepseek-v4-flash"].clone();
    r.input = 42.;
    custom.insert("deepseek-v4-flash".into(), r);
    assert_eq!(
        estimate(
            &defaults(),
            &custom,
            "deepseek-v4-flash",
            &Usage {
                input: 1000000,
                ..Default::default()
            },
            now()
        ),
        Some((true, 42.))
    );
}
#[test]
#[ignore = "本机只读采样，用临时数据库"]
fn local() {
    let root = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let mut db = open(&dir.path().join("temp.sqlite")).unwrap();
    let mut cfg = Settings::default();
    let t = now();
    for (a, p) in [
        ("antigravity", ".gemini"),
        ("deepseek", ".dsh/sessions"),
        ("codex", ".codex/sessions"),
        ("claude", ".claude/projects"),
    ] {
        let s = src(root.join(p));
        if !s.path.exists() {
            continue;
        }
        let fs = files(a, &s).unwrap();
        let start = Instant::now();
        cfg.sources.insert(a.into(), s.clone());
        save(&db, &cfg).unwrap();
        for f in &fs {
            ingest(&mut db, a, &s, f, t - 30 * DAY).unwrap();
        }
        let cold = start.elapsed();
        let signatures = |f: &PathBuf| fs::metadata(f).map(|m| (m.len(), m.modified().ok())).ok();
        let before: std::collections::HashMap<_, _> =
            fs.iter().map(|f| (f, signatures(f))).collect();
        let start = Instant::now();
        let mut active = 0;
        for f in files(a, &s).unwrap() {
            let d = ingest(&mut db, a, &s, &f, t - 30 * DAY).unwrap();
            if d.changed {
                active += 1;
                let signature = signatures(&f);
                let repeated = ingest(&mut db, a, &s, &f, t - 30 * DAY).unwrap();
                if before.get(&f) == Some(&signature) && signatures(&f) == signature {
                    assert!(!repeated.changed, "稳定日志被重复计算")
                }
            }
        }
        let warm = start.elapsed();
        let r = report(&db, 30, a, 0, t).unwrap();
        println!(
            "{a} files={} active={active} calls={} tokens={} unpriced={} cold={cold:?} warm={warm:?}",
            fs.len(),
            r.sum.calls,
            r.sum.tokens,
            r.sum.unknown
        );
    }
    for days in [1, 7, 30] {
        let start = Instant::now();
        let r = report(&db, days, "", 0, t).unwrap();
        println!("{days}d calls={} query={:?}", r.sum.calls, start.elapsed());
        if std::env::var_os("XINGTUAN_QA").is_some() {
            fs::write(
                format!("target/usage{days}.json"),
                serde_json::to_string(&r).unwrap(),
            )
            .unwrap();
        }
    }
}

#[test]
fn harness_route_and_custom_price() {
    let mut c = Cursor::default();
    let mut q = vec![];
    c.parse("deepseek",&json!({"type":"request/context","data":{"model":"[Cloud]DeepSeek-V4.1-Flash","provider":"rh"}}),0,&mut q);
    let e=c.parse("deepseek",&json!({"type":"assistant/message","time":now(),"data":{"usage":{"inputTokens":100,"outputTokens":1}}}),1,&mut q).unwrap();
    assert_eq!(e.model, "deepseek-v4.1-flash");
    assert_eq!(e.provider, "rh");
    assert!(estimate(&defaults(), &Rates::new(), &e.model, &e.usage, e.at).is_some());
}

#[test]
fn parser_accepts_string_and_unsigned_token_counts() {
    let mut cursor = Cursor::default();
    let mut quotas = vec![];
    let event = cursor
        .parse(
            "deepseek",
            &json!({
                "type": "assistant/message",
                "time": now(),
                "data": {
                    "usage": {
                        "inputTokens": "100",
                        "outputTokens": 25u64,
                        "cacheReadTokens": "5",
                        "cacheWriteTokens": 2u64
                    }
                }
            }),
            0,
            &mut quotas,
        )
        .unwrap();
    assert_eq!(
        event.usage,
        Usage {
            input: 100,
            output: 25,
            read: 5,
            write: 2
        }
    );
    assert_eq!(event.usage.total(), 132);
}

#[test]
fn switch_and_paginate() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("usage.json");
    let s = src(f.clone());
    let mut db = configured("grok", s.clone());
    let t = now();
    let records:Vec<_>=(0..35).map(|i|json!({"session_id":i.to_string(),"created":t-i-1,"model":"grok-4.7","usage":{"input_tokens":20,"output_tokens":5}})).collect();
    fs::write(&f, serde_json::to_vec(&records).unwrap()).unwrap();
    ingest(&mut db, "grok", &s, &f, 0).unwrap();
    let r = report(&db, 7, "grok", 30, t).unwrap();
    assert_eq!(r.sessions.len(), 5);
    assert_eq!(r.session_count, 35);
    assert_eq!(r.sum.tokens, 875);
    fs::write(&f, serde_json::to_vec(&records[..1]).unwrap()).unwrap();
    ingest(&mut db, "grok", &s, &f, 0).unwrap();
    assert_eq!(report(&db, 7, "grok", 0, t).unwrap().sum.tokens, 25);
    assert_eq!(
        report(&db, 7, "grok", 0, t + 8 * DAY).unwrap().latest,
        t - 1
    )
}

#[test]
#[ignore = "仅读取已有统计库，核对行数和 Token 合计"]
fn local_legacy() {
    use rusqlite::{params, Connection, OpenFlags};
    let f = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
        .join("app.agenthud.windows/ingestion.sqlite");
    let old = Connection::open_with_flags(&f, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let t = now();
    let s = Source {
        path: f.clone(),
        legacy: true,
    };
    for a in AGENTS {
        let mut db = configured(a, s.clone());
        ingest(&mut db, a, &s, &f, t - 30 * DAY).unwrap();
        let r = report(&db, 30, a, 0, t).unwrap();
        let expected:(usize,i64)=old.query_row("SELECT count(*),coalesce(sum(input+output+cache_read+cache_write+reasoning),0) FROM usage_meter_event WHERE (source=?1 OR (?1='grok' AND source='grok-cli')) AND at_ms>=?2 AND at_ms<?3 AND input+output+cache_read+cache_write+reasoning>0",params![a,t-30*DAY,t], |r|Ok((r.get::<_,i64>(0)? as usize,r.get(1)?))).unwrap();
        println!("legacy {a}: {} calls {} tokens", r.sum.calls, r.sum.tokens);
        assert_eq!((r.sum.calls, r.sum.tokens), expected);
    }
}

#[test]
fn quota_windows_update_even_when_usage_is_duplicate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rollout-new.jsonl");
    let s = src(path.clone());
    let mut db = configured("codex", s.clone());
    let t = now();
    let event = |at, kind: &str, primary: Option<f64>, secondary: Option<f64>| {
        let window = |percent, minutes: i64| json!({"window_minutes":minutes,"used_percent":percent,"resets_at":t+minutes*60000});
        json!({"type":"event_msg","timestamp":at,"payload":{"type":"token_count",
        "info":{"total_token_usage":{"total_tokens":100},"last_token_usage":{"input_tokens":99,"output_tokens":1}},
        "rate_limits":{"limit_id":kind,"primary":primary.map(|v|window(v,300)),"secondary":secondary.map(|v|window(v,10080))}}})
    };
    fs::write(
        &path,
        format!("{}\n", event(t, "codex", Some(30.), Some(5.))),
    )
    .unwrap();
    ingest(&mut db, "codex", &s, &path, 0).unwrap();
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    for e in [
        event(t + 1, "codex", Some(35.), None),
        event(t + 2, "codex", None, Some(6.)),
        event(t + 3, "premium", Some(80.), Some(50.)),
        event(t - 1, "codex", Some(1.), None),
    ] {
        writeln!(file, "{e}").unwrap();
    }
    ingest(&mut db, "codex", &s, &path, 0).unwrap();
    let report1 = report(&db, 7, "", 0, t + 10).unwrap();
    assert_eq!(report1.sum.calls, 1);
    let q = report1.quotas;
    assert_eq!(q.len(), 2);
    assert_eq!((q[0].left, q[0].change, q[0].at), (65., -5., t + 1));
    assert_eq!((q[1].left, q[1].change, q[1].at), (94., -1., t + 2));
    let mut drift = event(t + 4, "codex", Some(36.), Some(6.));
    drift["payload"]["rate_limits"]["primary"]["resets_at"] = json!(t + 300 * 60000 + 1000);
    writeln!(file, "{drift}").unwrap();
    ingest(&mut db, "codex", &s, &path, 0).unwrap();
    let updated = read_quota(&db, "codex").unwrap();
    assert_eq!((updated[0].left, updated[0].change), (64., -1.));
    assert_eq!(updated[1].change, -1.);
    let mut next = updated.clone();
    let mut new_period = updated[0].clone();
    new_period.at += 300 * 60000;
    new_period.reset += 300 * 60000;
    new_period.change = 0.;
    new_period.changed_at = 0;
    new_period.left = 100.;
    merge_quota(&mut next, vec![new_period]);
    assert_eq!(next[0].change, 0.);
    assert_eq!(
        report(&db, 1, "", 0, t + 6 * 3600000).unwrap().quotas.len(),
        1
    );
    assert_eq!(report(&db, 30, "", 0, t + 8 * DAY).unwrap().quotas.len(), 0);
}
#[test]
fn defaults_respect_manual_and_disabled() {
    let mut cfg: Settings =
        serde_json::from_value(json!({"sources":{},"rates":{},"onboarding":true})).unwrap();
    cfg.sources
        .insert("codex".into(), src(PathBuf::from("custom")));
    cfg.disabled.insert("claude".to_string());
    let found = ["codex", "claude", "deepseek", "grok", "legacy"]
        .into_iter()
        .map(|k| (k.to_owned(), PathBuf::from(k)))
        .collect();
    assert!(auto_connect(&mut cfg, &found));
    assert_eq!(cfg.sources["codex"].path, PathBuf::from("custom"));
    assert!(!cfg.sources.contains_key("claude"));
    assert!(!cfg.sources.contains_key("legacy"));
    assert_eq!(cfg.sources.len(), 3);
    let db = open(std::path::Path::new(":memory:")).unwrap();
    save(&db, &cfg).unwrap();
    let mut reopened = load(&db).unwrap();
    assert!(!auto_connect(&mut reopened, &found));
}
#[test]
fn grok_cli_records() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".grok/sessions/one");
    fs::create_dir_all(&folder).unwrap();
    let s = src(dir.path().join(".grok/sessions"));
    let path = folder.join("updates.jsonl");
    let t = now();
    let x = json!({"timestamp":t-2,"params":{"sessionId":"private","update":{"_meta":{"modelId":"grok-4.6"}}}});
    let y = json!({"timestamp":t-1,"params":{"sessionId":"private","update":{"prompt_id":"abc","usage":{"modelCalls":19,"inputTokens":1568980,"outputTokens":12594,"totalTokens":1581574,"cachedReadTokens":1376640,"reasoningTokens":9841}}}});
    fs::write(&path, format!("{x}\n{y}\n{y}\n")).unwrap();
    fs::write(folder.join("chat_history.jsonl"), "").unwrap();
    assert_eq!(files("grok", &s).unwrap(), vec![path.clone()]);
    let mut db = configured("grok", s.clone());
    ingest(&mut db, "grok", &s, &path, 0).unwrap();
    let r = report(&db, 7, "", 0, t).unwrap();
    assert_eq!((r.sum.tokens, r.sum.calls), (1581574, 19));
    assert_eq!(r.sessions[0].total.calls, 19);
    assert_eq!(r.models[0].model, "grok-4.6");
    assert_eq!(r.sum.unknown, 0);
}
#[test]
fn migrate_old_data() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("v02.sqlite");
    let old = rusqlite::Connection::open(&path).unwrap();
    old.execute_batch("CREATE TABLE events(agent TEXT,id TEXT,file TEXT,session TEXT,at INTEGER,model TEXT,provider TEXT,i INTEGER,o INTEGER,r INTEGER,w INTEGER,PRIMARY KEY(agent,id)) WITHOUT ROWID;
    INSERT INTO events VALUES('codex','id','file','s',1234,'gpt-5.4','',10,2,0,0)").unwrap();
    drop(old);
    for _ in 0..2 {
        let db = open(&path).unwrap();
        let mut cfg = Settings::default();
        cfg.sources.insert("codex".into(), src(d.path().to_owned()));
        save(&db, &cfg).unwrap();
        let r = report(&db, 7, "", 0, 1235).unwrap();
        assert_eq!((r.sum.tokens, r.sum.calls), (12, 1));
    }
}
