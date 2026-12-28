use crate::{
    parser::{key, merge_quota, name, Cursor, Event, Quota, Usage, AGENTS},
    prices::{self, Rates},
};
use anyhow::{ensure, Result};
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub const DAY: i64 = 86_400_000;
pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Source {
    pub path: PathBuf,
    pub legacy: bool,
}
pub type Sources = BTreeMap<String, Source>;
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub sources: Sources,
    pub rates: Rates,
    pub onboarding: bool,
    #[serde(default)]
    pub disabled: std::collections::BTreeSet<String>,
    #[serde(default)]
    pub rail_hidden: std::collections::BTreeSet<String>,
    #[serde(default)]
    pub single_ring: bool,
    #[serde(default)]
    pub agy_enabled: bool,
}

pub fn auto_connect(cfg: &mut Settings, found: &BTreeMap<String, PathBuf>) -> bool {
    let mut changed = false;
    for (agent, path) in found {
        if !AGENTS.contains(&agent.as_str())
            || cfg.disabled.contains(agent)
            || cfg.sources.contains_key(agent)
        {
            continue;
        }
        cfg.sources.insert(
            agent.clone(),
            Source {
                path: path.clone(),
                legacy: false,
            },
        );
        changed = true
    }
    changed
}

pub fn open(file: &Path) -> Result<Connection> {
    let db = Connection::open(file)?;
    db.busy_timeout(std::time::Duration::from_secs(4))?;
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA secure_delete=ON;
        CREATE TABLE IF NOT EXISTS preferences(id INTEGER PRIMARY KEY,config TEXT);
        CREATE TABLE IF NOT EXISTS checkpoints(agent TEXT,file TEXT,len INTEGER,stamp INTEGER,pos INTEGER,cursor TEXT,PRIMARY KEY(agent,file)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS quotas(agent TEXT,account TEXT NOT NULL DEFAULT 'default',sample TEXT,PRIMARY KEY(agent,account)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS events(agent TEXT,id TEXT,file TEXT,session TEXT,account TEXT NOT NULL DEFAULT 'default',at INTEGER,model TEXT,provider TEXT,i INTEGER,o INTEGER,r INTEGER,w INTEGER,calls INTEGER NOT NULL DEFAULT 1,PRIMARY KEY(agent,id)) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS events_by_time ON events(at);
        CREATE INDEX IF NOT EXISTS events_by_agent_time ON events(agent,at);
        CREATE INDEX IF NOT EXISTS events_by_file ON events(agent,file);")?;
    let has_event_account = db
        .prepare("SELECT * FROM events LIMIT 0")?
        .column_names()
        .contains(&"account");
    if !has_event_account {
        db.execute(
            "ALTER TABLE events ADD COLUMN account TEXT NOT NULL DEFAULT 'default'",
            [],
        )?;
    }
    let has_event_calls = db
        .prepare("SELECT * FROM events LIMIT 0")?
        .column_names()
        .contains(&"calls");
    if !has_event_calls {
        db.execute(
            "ALTER TABLE events ADD COLUMN calls INTEGER NOT NULL DEFAULT 1",
            [],
        )?;
    }
    let has_quota_account = db
        .prepare("SELECT * FROM quotas LIMIT 0")?
        .column_names()
        .contains(&"account");
    if !has_quota_account {
        db.execute_batch(
            "ALTER TABLE quotas RENAME TO quotas_legacy;
             CREATE TABLE quotas(agent TEXT,account TEXT NOT NULL DEFAULT 'default',sample TEXT,PRIMARY KEY(agent,account)) WITHOUT ROWID;
             INSERT INTO quotas(agent,account,sample) SELECT agent,'default',sample FROM quotas_legacy;
             DROP TABLE quotas_legacy;",
        )?;
    }
    Ok(db)
}
pub fn load(db: &Connection) -> Result<Settings> {
    use rusqlite::OptionalExtension;
    let cfg = db
        .query_row("SELECT config FROM preferences WHERE id=1", [], |r| {
            r.get::<_, String>(0)
        })
        .optional()?;
    Ok(match cfg {
        Some(v) => serde_json::from_str(&v)?,
        None => Settings::default(),
    })
}
pub fn save(db: &Connection, cfg: &Settings) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO preferences VALUES(1,?1)",
        [serde_json::to_string(cfg)?],
    )?;
    Ok(())
}
pub fn clear(db: &Connection, a: &str) -> Result<()> {
    db.execute("DELETE FROM events WHERE agent=?1", [a])?;
    db.execute("DELETE FROM checkpoints WHERE agent=?1", [a])?;
    db.execute("DELETE FROM quotas WHERE agent=?1", [a])?;
    Ok(())
}

fn input_file(agent: &str, path: &Path) -> bool {
    let n = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    match agent {
        "grok"
            if path
                .ancestors()
                .any(|p| p.file_name().is_some_and(|x| x == ".grok")) =>
        {
            n == "updates.jsonl"
        }
        "codex" => n.ends_with(".jsonl") && (n.starts_with("rollout-") || n.starts_with("codex-")),
        "deepseek" => {
            n.ends_with(".jsonl.zstd") || n.ends_with(".jsonl.zst") || n.ends_with(".jsonl")
        }
        "claude" => n.ends_with(".jsonl"),
        "antigravity" if path.parent().is_some_and(|p| p.ends_with("conversations")) => {
            n.ends_with(".db")
        }
        "antigravity" if n.ends_with(".db") => n.len() == 39,
        _ => n.ends_with(".jsonl") || n.ends_with(".json"),
    }
}
pub fn roots(agent: &str, source: &Source) -> Vec<PathBuf> {
    if agent == "antigravity" && !source.legacy {
        crate::antigravity::roots(&source.path)
    } else {
        vec![source.path.clone()]
    }
}
fn wal_path(path: &Path) -> PathBuf {
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    wal.into()
}
pub fn files(agent: &str, source: &Source) -> Result<Vec<PathBuf>> {
    if source.path.is_file() {
        return Ok(vec![source.path.clone()]);
    }
    let mut queue = roots(agent, source);
    let mut items = Vec::new();
    while let Some(dir) = queue.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let ty = entry.file_type()?;
            if ty.is_symlink() {
                continue;
            }
            if ty.is_dir() {
                if !entry.file_name().to_string_lossy().starts_with('.') {
                    queue.push(entry.path())
                }
            } else if ty.is_file() && input_file(agent, &entry.path()) {
                let meta = entry.metadata()?;
                let mut modified = meta.modified()?;
                if agent == "antigravity" && entry.path().extension().is_some_and(|s| s == "db") {
                    if let Ok(wal) = fs::metadata(wal_path(&entry.path())) {
                        if wal.len() > 0 {
                            modified = modified.max(wal.modified()?)
                        }
                    }
                }
                if modified.elapsed().unwrap_or_default().as_secs() < 31 * 86400 {
                    items.push((modified, entry.path()))
                }
            }
        }
    }
    items.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
    Ok(items.into_iter().map(|(_, p)| p).collect())
}
pub fn accepts(agent: &str, source: &Source, path: &Path) -> bool {
    if source.path == path {
        return true;
    }
    !source.legacy && path.starts_with(&source.path) && input_file(agent, path)
}
#[derive(Default)]
pub struct Delta {
    pub changed: bool,

    pub count: usize,
}
impl Delta {
    fn mark(&mut self) {
        self.changed = true;
        self.count += 1;
    }
}
fn put(db: &Connection, a: &str, file: &str, e: Event, d: &mut Delta) -> Result<()> {
    let u = e.usage;
    let mut stmt=db.prepare_cached("INSERT INTO events(agent,id,file,session,account,at,model,provider,i,o,r,w,calls)
      VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
      ON CONFLICT(agent,id) DO UPDATE SET account=excluded.account,calls=excluded.calls,i=excluded.i,o=excluded.o,r=excluded.r,w=excluded.w,model=excluded.model,provider=excluded.provider
      WHERE excluded.i+excluded.o+excluded.r+excluded.w>=events.i+events.o+events.r+events.w")?;
    if stmt.execute(params![
        a, e.id, file, e.session, e.account, e.at, e.model, e.provider, u.input, u.output, u.read,
        u.write, e.calls
    ])? > 0
    {
        d.mark()
    }
    Ok(())
}
fn legacy(
    db: &Connection,
    a: &str,
    file: &str,
    source: &Source,
    lower: i64,
    d: &mut Delta,
) -> Result<()> {
    let old = Connection::open_with_flags(&source.path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    old.execute_batch(
        "PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;",
    )?;
    let mut stmt=old.prepare("SELECT contribution,event_key,model,at_ms,input,output,cache_read,cache_write,reasoning FROM usage_meter_event WHERE (source=?1 OR (?1='grok' AND source='grok-cli')) AND at_ms>=?2")?;
    let mut rows = stmt.query(params![a, lower])?;
    while let Some(row) = rows.next()? {
        let s: String = row.get(0)?;
        let event: String = row.get(1)?;
        let model: String = row.get(2)?;
        let (m, p) = model.split_once('#').unwrap_or((&model, ""));
        let u = Usage {
            input: row.get(4)?,
            output: row.get::<_, i64>(5)?.saturating_add(row.get(8)?),
            read: row.get(6)?,
            write: row.get(7)?,
        };
        if !u.valid() {
            continue;
        }
        let e = Event {
            id: key(&format!("{s}:{event}")),
            session: key(&s),
            account: "default".into(),
            model: name(m),
            provider: if p.is_empty() { String::new() } else { name(p) },
            at: row.get(3)?,
            usage: u,
            calls: 1,
        };
        put(db, a, file, e, d)?
    }
    Ok(())
}
fn stamp(path: &Path) -> Result<(u64, i64)> {
    let m = fs::metadata(path)?;
    Ok((
        m.len(),
        m.modified()?.duration_since(UNIX_EPOCH)?.as_nanos() as i64,
    ))
}
fn read_usage(
    input: impl Read,
    agent: &str,
    ctx: &mut Cursor,
    start: u64,
    lower: i64,
    mut add: impl FnMut(Event) -> Result<()>,
    q: &mut Vec<(String, Quota)>,
) -> Result<u64> {
    let mut buf = BufReader::with_capacity(128 * 1024, input);
    let mut line = Vec::new();
    let mut offset = start;
    loop {
        line.clear();
        let n = (&mut buf)
            .take(16 * 1024 * 1024)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        if n == 16 * 1024 * 1024 && !line.ends_with(b"\n") {
            offset += n as u64 + buf.skip_until(b'\n')? as u64;
            continue;
        }
        let needed = match agent {
            "codex" => [
                "token_count",
                "turn_context",
                "session_meta",
                "turn.completed",
                "thread.started",
            ]
            .iter()
            .any(|k| contains(&line, k)),
            "claude" => contains(&line, "\"assistant\"") && contains(&line, "\"usage\""),
            _ => true,
        };
        if needed || !line.ends_with(b"\n") {
            match serde_json::from_slice::<serde_json::Value>(&line) {
                Ok(v) => {
                    let mut samples = Vec::new();
                    if let Some(e) = ctx.parse(agent, &v, offset, &mut samples) {
                        if e.at >= lower {
                            add(e)?
                        }
                    }
                    let account = if ctx.account.is_empty() {
                        "default".into()
                    } else {
                        ctx.account.clone()
                    };
                    q.extend(samples.into_iter().map(|sample| (account.clone(), sample)));
                }
                Err(_) if !line.ends_with(b"\n") => break,
                Err(_) => {}
            }
        }
        offset += n as u64
    }
    Ok(offset)
}
fn contains(line: &[u8], needle: &str) -> bool {
    memchr::memmem::find(line, needle.as_bytes()).is_some()
}

pub fn ingest(
    db: &mut Connection,
    agent: &str,
    source: &Source,
    path: &Path,
    lower: i64,
) -> Result<Delta> {
    use rusqlite::OptionalExtension;
    let mut change = Delta::default();
    let file = key(&path.to_string_lossy());
    let (mut len, mut modified) = stamp(path)?;
    let native = agent == "antigravity"
        && path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("db"));
    if source.legacy || native {
        if let Ok((bytes, t)) = stamp(&wal_path(path)) {
            if bytes > 0 {
                modified = modified.max(t);
                len += bytes;
            }
        }
    }
    let prior = db
        .query_row(
            "SELECT len,stamp,pos,cursor FROM checkpoints WHERE agent=?1 AND file=?2",
            params![agent, file],
            |r| {
                Ok((
                    r.get::<_, i64>(0)? as u64,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)? as u64,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    if let Some((l, t, _, _)) = &prior {
        if (*l, *t) == (len, modified) {
            return Ok(change);
        }
    }
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let packed = matches!(ext.as_str(), "zstd" | "zst");
    let append =
        prior.as_ref().is_some_and(|p| len > p.0) && !source.legacy && !packed && ext == "jsonl";
    let mut ctx = Cursor {
        session: file.clone(),
        account: "default".into(),
        ..Cursor::default()
    };
    if agent == "deepseek"
        && path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .starts_with("session.v1.")
    {
        ctx.session = key(&path
            .parent()
            .and_then(Path::file_name)
            .unwrap_or_default()
            .to_string_lossy())
    }
    let tx = db.transaction()?;
    let mut start = 0;
    if let Some((_, _, pos, state)) = prior {
        if append {
            start = pos;
            ctx = serde_json::from_str(&state)?;
        } else {
            if tx.execute(
                "DELETE FROM events WHERE agent=?1 AND file=?2",
                params![agent, file],
            )? > 0
            {
                change.changed = true;
            }
        }
    }
    let mut q = vec![];
    let pos = if native {
        crate::antigravity::read(path, lower, |e| put(&tx, agent, &file, e, &mut change))?;
        len
    } else if source.legacy {
        legacy(&tx, agent, &file, source, lower, &mut change)?;
        len
    } else {
        let mut f = fs::File::open(path)?;
        f.seek(SeekFrom::Start(start))?;
        let mut write = |e| put(&tx, agent, &file, e, &mut change);
        if packed {
            read_usage(
                zstd::Decoder::new(f.take(len))?,
                agent,
                &mut ctx,
                0,
                lower,
                write,
                &mut q,
            )?
        } else if ext == "json" {
            ensure!(len <= 16 * 1024 * 1024, "文件过大，请使用 JSONL");
            let v: serde_json::Value = serde_json::from_reader(f)?;
            let rows = v
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(std::slice::from_ref(&v));
            for (i, v) in rows.iter().enumerate() {
                let mut samples = Vec::new();
                if let Some(e) = ctx.parse(agent, v, i as u64, &mut samples) {
                    if e.at >= lower {
                        write(e)?
                    }
                }
                let account = if ctx.account.is_empty() {
                    "default".into()
                } else {
                    ctx.account.clone()
                };
                q.extend(samples.into_iter().map(|sample| (account.clone(), sample)));
            }
            len
        } else {
            read_usage(
                f.take(len - start),
                agent,
                &mut ctx,
                start,
                lower,
                write,
                &mut q,
            )?
        }
    };
    if !q.is_empty() {
        let mut grouped = BTreeMap::<String, Vec<Quota>>::new();
        for (account, sample) in q {
            grouped.entry(account).or_default().push(sample);
        }
        for (account, samples) in grouped {
            let mut prev = read_quota_for(&tx, agent, &account)?;
            merge_quota(&mut prev, samples);
            tx.execute(
                "INSERT OR REPLACE INTO quotas(agent,account,sample) VALUES(?1,?2,?3)",
                params![agent, account, serde_json::to_string(&prev)?],
            )?;
        }
    }
    tx.execute(
        "INSERT OR REPLACE INTO checkpoints VALUES(?1,?2,?3,?4,?5,?6)",
        params![
            agent,
            file,
            len as i64,
            modified,
            pos as i64,
            serde_json::to_string(&ctx)?
        ],
    )?;
    tx.commit()?;
    Ok(change)
}
pub fn read_quota(db: &Connection, agent: &str) -> Result<Vec<Quota>> {
    read_quota_for(db, agent, "default")
}

pub fn read_quota_for(db: &Connection, agent: &str, account: &str) -> Result<Vec<Quota>> {
    use rusqlite::OptionalExtension;
    let q = db
        .query_row(
            "SELECT sample FROM quotas WHERE agent=?1 AND account=?2",
            params![agent, account],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    Ok(match q {
        Some(raw) => serde_json::from_str(&raw)?,
        None => vec![],
    })
}

#[derive(Clone, Serialize, Debug)]
pub struct AccountQuota {
    pub agent: String,
    pub account: String,
    pub label: String,
    pub samples: Vec<Quota>,
}

pub fn account_label(account: &str) -> String {
    if account.is_empty() || account == "default" {
        return "默认账户".into();
    }
    let tail: String = account
        .chars()
        .rev()
        .take(8)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("账户 · {tail}")
}

pub fn read_quotas(db: &Connection, agent: &str) -> Result<Vec<AccountQuota>> {
    let mut stmt = db.prepare(
        "SELECT account,sample FROM quotas WHERE agent=?1 ORDER BY CASE account WHEN 'default' THEN 0 ELSE 1 END,account",
    )?;
    let rows = stmt
        .query_map([agent], |row| {
            let account: String = row.get(0)?;
            let raw: String = row.get(1)?;
            let samples = serde_json::from_str(&raw).unwrap_or_default();
            Ok(AccountQuota {
                agent: agent.to_owned(),
                label: account_label(&account),
                account,
                samples,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

#[derive(Default, Clone, Serialize, Debug)]
pub struct Total {
    pub tokens: i64,
    pub calls: usize,
    pub usage: Usage,
    pub usd: f64,
    pub cny: f64,
    pub unknown: i64,
    pub at: i64,
}
impl Total {
    fn add(&mut self, u: &Usage, at: i64, price: Option<(bool, f64)>, calls: usize) {
        self.usage.input += u.input;
        self.usage.output += u.output;
        self.usage.read += u.read;
        self.usage.write += u.write;
        self.tokens += u.total();
        self.calls += calls;
        self.at = self.at.max(at);
        match price {
            Some((true, v)) => self.cny += v,
            Some((false, v)) => self.usd += v,
            None => self.unknown += u.total(),
        }
    }
}
#[derive(Default, Serialize)]
pub struct Session {
    pub agent: String,
    pub account: String,
    pub id: String,
    pub models: Vec<String>,
    pub total: Total,
}
#[derive(Serialize)]
pub struct Breakdown {
    pub agent: String,
    pub account: String,
    pub model: String,
    pub provider: String,
    pub total: Total,
}
#[derive(Serialize)]
pub struct Report {
    pub since: i64,
    pub until: i64,
    pub latest: i64,
    pub totals: BTreeMap<String, Total>,
    pub sum: Total,
    pub sessions: Vec<Session>,
    pub session_count: usize,
    pub models: Vec<Breakdown>,
    pub series: Vec<Total>,
    pub quotas: Vec<Quota>,
    pub quota_accounts: Vec<AccountQuota>,
    pub account_totals: Vec<AccountTotal>,
}
#[derive(Serialize)]
pub struct AccountTotal {
    pub agent: String,
    pub account: String,
    pub label: String,
    pub total: Total,
}
pub fn report(
    db: &Connection,
    days: i64,
    filter: &str,
    offset: usize,
    until: i64,
) -> Result<Report> {
    ensure!(
        matches!(days, 1 | 7 | 30) && (filter.is_empty() || AGENTS.contains(&filter)),
        "无效的时间范围或来源"
    );
    let cfg = load(db)?;
    let base = prices::defaults();
    let since = until - days * DAY;
    let mut totals = BTreeMap::<String, Total>::new();
    let mut sum = Total::default();
    let mut sessions = HashMap::<(String, String, String), Session>::new();
    let mut account_totals = HashMap::<(String, String), Total>::new();
    let mut parts = HashMap::new();
    let mut series = vec![Total::default(); if days == 1 { 24 } else { days as usize }];
    let mut stmt = db.prepare_cached(
        "SELECT agent,account,session,at,model,provider,i,o,r,w,calls FROM events WHERE at>=?1 AND at<?2",
    )?;
    let mut rows = stmt.query(params![since, until])?;
    while let Some(row) = rows.next()? {
        let a: String = row.get(0)?;
        let account: String = row.get(1)?;
        if !cfg.sources.contains_key(&a) {
            continue;
        }
        let at = row.get(3)?;
        let m: String = row.get(4)?;
        let u = Usage {
            input: row.get(6)?,
            output: row.get(7)?,
            read: row.get(8)?,
            write: row.get(9)?,
        };
        let calls = row.get::<_, u32>(10)? as usize;
        let price = prices::estimate(&base, &cfg.rates, &m, &u, at);
        totals
            .entry(a.clone())
            .or_default()
            .add(&u, at, price, calls);
        account_totals
            .entry((a.clone(), account.clone()))
            .or_default()
            .add(&u, at, price, calls);
        if !filter.is_empty() && a != filter {
            continue;
        }
        let id: String = row.get(2)?;
        let provider: String = row.get(5)?;
        sum.add(&u, at, price, calls);
        let bucket = (at - since) / if days == 1 { 3600000 } else { DAY };
        series[bucket as usize].add(&u, at, price, calls);
        let session = sessions
            .entry((a.clone(), account.clone(), id.clone()))
            .or_insert_with(|| Session {
                agent: a.clone(),
                account: account.clone(),
                id,
                ..Default::default()
            });
        session.total.add(&u, at, price, calls);
        if !session.models.contains(&m) {
            session.models.push(m.clone())
        }
        parts
            .entry((a, account, m, provider))
            .or_insert_with(Total::default)
            .add(&u, at, price, calls);
    }
    let mut sessions: Vec<_> = sessions.into_values().collect();
    let session_count = sessions.len();
    sessions.sort_unstable_by(|l, r| {
        r.total
            .at
            .cmp(&l.total.at)
            .then(l.id.cmp(&r.id))
            .then(l.agent.cmp(&r.agent))
    });
    let mut models: Vec<_> = parts
        .into_iter()
        .map(|((agent, account, model, provider), total)| Breakdown {
            agent,
            account,
            model,
            provider,
            total,
        })
        .collect();
    models.sort_by(|l, r| {
        r.total
            .tokens
            .cmp(&l.total.tokens)
            .then(l.model.cmp(&r.model))
            .then(l.agent.cmp(&r.agent))
    });
    let quota_agent = if filter.is_empty() { "codex" } else { filter };
    let quotas = read_quota(db, quota_agent)?
        .into_iter()
        .filter(|q| q.reset > until)
        .collect();
    let mut quota_accounts = Vec::new();
    for agent in if filter.is_empty() {
        AGENTS.to_vec()
    } else {
        vec![filter]
    } {
        quota_accounts.extend(read_quotas(db, agent)?);
    }
    let mut account_totals: Vec<_> = account_totals
        .into_iter()
        .map(|((agent, account), total)| AccountTotal {
            agent,
            label: account_label(&account),
            account,
            total,
        })
        .collect();
    account_totals.sort_by(|a, b| a.agent.cmp(&b.agent).then(a.label.cmp(&b.label)));
    let latest = db.query_row(
        "SELECT COALESCE(MAX(at),0) FROM events WHERE at<?1 AND (?2='' OR agent=?2)",
        params![until, filter],
        |r| r.get(0),
    )?;
    Ok(Report {
        since,
        until,
        latest,
        totals,
        sum,
        sessions: sessions.into_iter().skip(offset).take(30).collect(),
        session_count,
        models,
        series,
        quotas,
        quota_accounts,
        account_totals,
    })
}
