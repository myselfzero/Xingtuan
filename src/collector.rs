use notify::{EventKind, RecursiveMode, Watcher};
use rusqlite::Connection;
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter};
use xingtuan::ledger::{self, now, Settings, DAY};

#[derive(Clone, Default, Serialize)]
pub struct Status {
    pending: usize,
    last: i64,
    failed: BTreeSet<String>,
    polling: BTreeSet<String>,
}
pub enum Action {
    Scan,
    Claude,
    Path(PathBuf),
    Save(Settings, mpsc::Sender<Result<(), String>>),
}
pub struct Store {
    pub db: PathBuf,
    pub tx: mpsc::Sender<Action>,
    pub status: Arc<Mutex<Status>>,
}
pub fn start(app: AppHandle, path: PathBuf, db: Connection, cfg: Settings) -> Store {
    let (tx, rx) = mpsc::channel();
    let state = Store {
        db: path,
        tx: tx.clone(),
        status: Default::default(),
    };
    let status = state.status.clone();
    std::thread::spawn(move || {
        let mut worker = Worker {
            app,
            db,
            cfg,
            tx,
            queue: VecDeque::new(),
            queued: HashSet::new(),
            watcher: None,
            status,
            stats: Status::default(),
        };
        worker.run(rx)
    });
    state
}
struct Worker {
    app: AppHandle,
    db: Connection,
    cfg: Settings,
    tx: mpsc::Sender<Action>,
    queue: VecDeque<(String, PathBuf)>,
    queued: HashSet<(String, PathBuf)>,
    watcher: Option<notify::RecommendedWatcher>,
    status: Arc<Mutex<Status>>,
    stats: Status,
}
impl Worker {
    fn publish(&mut self) {
        self.stats.pending = self.queue.len();
        if self.queue.is_empty() {
            self.stats.last = now()
        }
        *self.status.lock().unwrap() = self.stats.clone();
        let _ = self.app.emit("usage-changed", &self.stats);
    }
    fn scan(&mut self, manual: bool) {
        if !std::env::args().any(|a| a == "--smoke-test") {
            crate::limits::refresh(&self.app, &self.cfg, manual);
        }
        self.queue.clear();
        self.queued.clear();
        self.stats.failed.clear();
        self.stats.polling.clear();
        self.watcher = None;
        let tx = self.tx.clone();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(e) = res {
                if matches!(e.kind, EventKind::Modify(_) | EventKind::Create(_)) {
                    for path in e.paths {
                        let _ = tx.send(Action::Path(path));
                    }
                }
            }
        })
        .ok();
        if !std::env::args().any(|a| a == "--smoke-test") && self.cfg.sources.contains_key("claude")
        {
            if let Some(w) = watcher.as_mut() {
                let folder = crate::claude::folder();
                if folder.is_dir() {
                    let _ = w.watch(&folder, RecursiveMode::NonRecursive);
                }
                if let Some(history) = crate::claude::desktop::discover() {
                    if let Some(dir) = history.parent() {
                        let _ = w.watch(dir, RecursiveMode::NonRecursive);
                    }
                }
            }
        }
        let _ = self
            .db
            .execute("DELETE FROM events WHERE at<?1", [now() - 30 * DAY]);
        let mut sources: Vec<_> = self.cfg.sources.iter().collect();
        sources.sort_by_key(|(a, _)| a.as_str() != "codex");
        for (agent, s) in sources {
            for path in ledger::roots(agent, s) {
                let dir = path.is_dir();
                let root = if dir {
                    &path
                } else {
                    path.parent().unwrap_or(&path)
                };
                let mode = if dir {
                    RecursiveMode::Recursive
                } else {
                    RecursiveMode::NonRecursive
                };
                if watcher
                    .as_mut()
                    .is_none_or(|w| w.watch(root, mode).is_err())
                {
                    self.stats.polling.insert(agent.clone());
                }
            }
            if agent == "claude" && s.path.ends_with(crate::claude::desktop::FILE) {
                continue;
            }
            match ledger::files(agent, s) {
                Ok(paths) => self
                    .queue
                    .extend(paths.into_iter().map(|p| (agent.clone(), p))),
                Err(_) => {
                    self.stats.failed.insert(agent.clone());
                }
            }
        }
        self.watcher = watcher;
        self.publish();
    }
    fn update(&mut self, cfg: Settings) -> anyhow::Result<()> {
        let tx = self.db.transaction()?;
        for (a, src) in &self.cfg.sources {
            if cfg.sources.get(a) != Some(src) {
                ledger::clear(&tx, a)?
            }
        }
        ledger::save(&tx, &cfg)?;
        tx.commit()?;
        let changed = self.cfg.sources != cfg.sources || self.cfg.agy_enabled != cfg.agy_enabled;
        self.cfg = cfg;
        if changed {
            self.scan(false)
        } else {
            self.publish()
        }
        Ok(())
    }
    fn enqueue(&mut self, p: &Path) {
        for (a, s) in &self.cfg.sources {
            let path = if s.legacy
                && p == s.path.with_file_name(format!(
                    "{}-wal",
                    s.path.file_name().unwrap_or_default().to_string_lossy()
                ))
            {
                s.path.clone()
            } else if a == "antigravity" && p.extension().is_some_and(|s| s == "db-wal") {
                p.with_extension("db")
            } else {
                p.to_owned()
            };
            if ledger::accepts(a, s, &path)
                && path.is_file()
                && self.queued.insert((a.clone(), path.clone()))
            {
                self.queue.push_front((a.clone(), path));
            }
        }
    }
    fn run(&mut self, rx: mpsc::Receiver<Action>) {
        let interval = Duration::from_secs(300);
        let claude_usage = crate::claude::folder().join("usage.json");
        let mut next = Instant::now() + interval;
        let mut tick = Instant::now() - Duration::from_secs(1);
        self.scan(false);
        loop {
            if Instant::now() >= next && self.queue.is_empty() {
                self.scan(false);
                next = Instant::now() + interval;
            }
            let wait = if self.queue.is_empty() {
                next.saturating_duration_since(Instant::now())
            } else {
                Duration::ZERO
            };
            match rx.recv_timeout(wait) {
                Ok(Action::Claude) => {
                    self.scan(false);
                }
                Ok(Action::Scan) => {
                    self.scan(true);
                    next = Instant::now() + interval;
                }
                Ok(Action::Save(cfg, reply)) => {
                    let result = self
                        .update(cfg)
                        .map_err(|_| "无法保存设置，请检查磁盘空间".to_owned());
                    let _ = reply.send(result);
                }
                Ok(Action::Path(p)) => {
                    if p == claude_usage || p.ends_with(crate::claude::desktop::FILE) {
                        crate::limits::read_claude(&self.app, &self.cfg);
                        let _ = self.app.emit("limits-changed", ());
                    } else {
                        self.enqueue(&p);
                    }
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                _ => {}
            }
            let Some((a, p)) = self.queue.pop_front() else {
                continue;
            };
            self.queued.remove(&(a.clone(), p.clone()));
            if ledger::ingest(
                &mut self.db,
                &a,
                &self.cfg.sources[&a],
                &p,
                now() - 30 * DAY,
            )
            .is_err()
            {
                self.stats.failed.insert(a);
            }
            if self.queue.is_empty() || tick.elapsed() >= Duration::from_millis(900) {
                self.publish();
                tick = Instant::now();
            }
        }
    }
}
