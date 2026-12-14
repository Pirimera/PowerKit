//! One ordered worker per session. History changes must be applied in order,
//! while at most the latest pending inventory needs to reach disk.
use super::*;
use std::io;
use std::sync::Mutex;

#[derive(Default)]
pub(super) struct Files {
    pub(super) cache_path: Option<PathBuf>,
    generation: u64,
    writer: Option<Writer>,
}

enum Request {
    Open(u64, PathBuf),
    Append(HistoryEntry),
    Clear,
    Cache,
    Flush(mpsc::Sender<()>),
}

enum Event {
    Loaded(u64, History),
    Failed(Notice),
}

#[derive(Default)]
struct PendingCache(Mutex<Option<(PathBuf, InstalledCache)>>);

impl PendingCache {
    // Only the first replacement wakes the writer. Never lock while encoding
    // or writing a cache, so a blocked disk cannot stall UI input.
    fn replace(&self, path: PathBuf, cache: InstalledCache) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace((path, cache))
            .is_none()
    }
    fn take(&self) -> Option<(PathBuf, InstalledCache)> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

struct Writer {
    requests: mpsc::Sender<Request>,
    events: Receiver<Event>,
    pending_cache: Arc<PendingCache>,
}

impl Writer {
    fn start(catalog: Arc<dyn PackageCatalog>) -> Self {
        let (requests, jobs) = mpsc::channel();
        let (reports, events) = mpsc::channel();
        let pending_cache = Arc::new(PendingCache::default());
        let pending = pending_cache.clone();
        std::thread::spawn(move || {
            let mut history = History::default();
            let mut path = PathBuf::new();
            let mut readable = false;
            for job in jobs {
                let failure = match job {
                    Request::Open(generation, file) => {
                        path = file;
                        let loaded = match catalog.read_text(&path) {
                            Ok(text) => Some(History::parse(&text)),
                            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                                Some(History::default())
                            }
                            Err(_) => None,
                        };
                        readable = loaded.is_some();
                        if let Some(saved) = loaded {
                            history = saved.clone();
                            let _ = reports.send(Event::Loaded(generation, saved));
                            None
                        } else {
                            Some(Notice::HistoryReadFailed)
                        }
                    }
                    Request::Cache => pending.take().and_then(|(file, cache)| {
                        catalog
                            .write_text(&file, &cache.serialize())
                            .err()
                            .map(|_| Notice::CacheWriteFailed)
                    }),
                    Request::Flush(reply) => {
                        let _ = reply.send(());
                        None
                    }
                    change => {
                        // A failed read must not replace an unknown history file
                        // with only the latest operation. Explicit Clear can reset it.
                        if let Request::Append(entry) = change {
                            history.push(entry);
                        } else {
                            history.clear();
                            readable = true;
                        }
                        if readable {
                            catalog
                                .write_text(&path, &history.serialize())
                                .err()
                                .map(|_| Notice::HistoryWriteFailed)
                        } else {
                            Some(Notice::HistoryReadFailed)
                        }
                    }
                };
                if let Some(notice) = failure {
                    let _ = reports.send(Event::Failed(notice));
                }
            }
        });
        Self {
            requests,
            events,
            pending_cache,
        }
    }
}

impl Files {
    fn writer(&mut self, catalog: &Arc<dyn PackageCatalog>) -> &Writer {
        self.writer
            .get_or_insert_with(|| Writer::start(catalog.clone()))
    }

    /// Use only the remainder of the existing shutdown budget. The worker
    /// continues receiving jobs if the module is enabled again in this session.
    pub(super) fn flush(&self, deadline: Instant) {
        if let Some(writer) = &self.writer {
            let (reply, received) = mpsc::channel();
            if writer.requests.send(Request::Flush(reply)).is_ok() {
                let _ = received.recv_timeout(deadline.saturating_duration_since(Instant::now()));
            }
        }
    }
}

impl Session {
    pub fn load_history(&mut self, path: PathBuf) {
        self.files.generation += 1;
        let request = Request::Open(self.files.generation, path);
        if self
            .files
            .writer(&self.catalog)
            .requests
            .send(request)
            .is_err()
        {
            self.notice = Some(Notice::HistoryReadFailed);
        }
    }

    pub fn clear_history(&mut self) {
        self.reset_retry();
        self.history.clear();
        self.focus_problem = None;
        self.diagnostics.clear();
        self.problems.clear();
        self.discover_problem = None;
        if self.files.generation != 0 {
            self.files.generation += 1;
            self.send_history(Request::Clear);
        }
    }

    pub(super) fn save_history(&mut self) {
        if self.files.generation != 0 {
            let entry = self.history.newest_first().next().cloned();
            if let Some(entry) = entry {
                self.send_history(Request::Append(entry));
            }
        }
    }

    fn send_history(&mut self, request: Request) {
        if self
            .files
            .writer(&self.catalog)
            .requests
            .send(request)
            .is_err()
        {
            self.notice = Some(Notice::HistoryWriteFailed);
        }
    }

    /// Sets where the Installed list is saved. A cold load shows it first.
    pub fn set_installed_cache(&mut self, path: PathBuf) {
        self.files.cache_path = Some(path);
    }

    pub(super) fn save_installed_cache(
        &mut self,
        packages: &[PackageSummary],
        store_managed: &BTreeSet<PackageKey>,
        checked_at: &str,
    ) {
        let Some(path) = self.files.cache_path.clone() else {
            return;
        };
        let cache = InstalledCache {
            checked_at: checked_at.to_string(),
            packages: packages.to_vec(),
            store_managed: store_managed.clone(),
        };
        let writer = self.files.writer(&self.catalog);
        if writer.pending_cache.replace(path, cache)
            && writer.requests.send(Request::Cache).is_err()
        {
            self.notice = Some(Notice::CacheWriteFailed);
        }
    }

    pub(super) fn poll_files(&mut self) -> bool {
        let Some(writer) = &self.files.writer else {
            return false;
        };
        let mut changed = false;
        for event in writer.events.try_iter() {
            match event {
                Event::Loaded(generation, mut saved) if generation == self.files.generation => {
                    // The worker saw Open before any Append. In memory, recent
                    // operations may already be visible by the time we poll.
                    let recent: Vec<_> = self.history.newest_first().cloned().collect();
                    for entry in recent.into_iter().rev() {
                        saved.push(entry);
                    }
                    self.history = saved;
                    Self::overlay_history_dates(&self.history, &mut self.installed_packages);
                }
                Event::Loaded(..) => continue,
                Event::Failed(notice) => self.notice = Some(notice),
            }
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::FakeCatalog;

    fn rig() -> (Session, Arc<FakeCatalog>, PathBuf) {
        let catalog = Arc::new(FakeCatalog::default());
        let session = Session::new(Arc::new(catalog.clone()));
        (session, catalog, PathBuf::from("history.txt"))
    }

    fn entry(id: &str) -> HistoryEntry {
        HistoryEntry {
            time: "2026-12-15 10:00".into(),
            kind: OperationKind::Update,
            key: PackageKey::new(ManagerKind::WinGet, "winget", id),
            name: id.into(),
            outcome: HistoryOutcome::Succeeded,
            log: String::new(),
        }
    }

    fn flush(session: &mut Session) {
        session
            .files
            .flush(Instant::now() + Duration::from_secs(20));
        session.poll_files();
    }

    fn seed(catalog: &Arc<FakeCatalog>, path: &std::path::Path) {
        let mut saved = History::default();
        saved.push(entry("old"));
        catalog.write_text(path, &saved.serialize()).unwrap();
    }

    #[test]
    fn pending_history_read_merges_with_new_operations_on_screen_and_disk() {
        let (mut session, catalog, path) = rig();
        seed(&catalog, &path);
        session.load_history(path.clone());
        session.history.push(entry("new"));
        session.save_history();
        flush(&mut session);
        let ids: Vec<_> = session
            .history
            .newest_first()
            .map(|item| item.key.id.as_str())
            .collect();
        assert_eq!(ids, ["new", "old"]);
        assert_eq!(session.history.serialize(), catalog.written(&path).unwrap());
    }

    #[test]
    fn clear_before_poll_discards_loaded_history_and_orders_later_writes() {
        let (mut session, catalog, path) = rig();
        seed(&catalog, &path);
        session.load_history(path.clone());
        session.history.push(entry("before"));
        session.save_history();
        session.clear_history();
        session.history.push(entry("after"));
        session.save_history();
        session.shutdown();
        session.poll_files();
        assert_eq!(session.history.len(), 1);
        assert_eq!(
            session.history.newest_first().next().unwrap().key.id,
            "after"
        );
        assert_eq!(session.history.serialize(), catalog.written(&path).unwrap());
    }

    #[test]
    fn storage_failure_is_visible_and_a_failed_history_read_never_clobbers_the_file() {
        let (mut session, catalog, path) = rig();
        seed(&catalog, &path);
        let original = catalog.written(&path);
        catalog.deny_storage(true, false);
        session.load_history(path.clone());
        session.history.push(entry("new"));
        session.save_history();
        flush(&mut session);
        assert_eq!(session.notice, Some(Notice::HistoryReadFailed));
        assert_eq!(catalog.written(&path), original);
        catalog.deny_storage(false, true);
        session.clear_history();
        flush(&mut session);
        assert_eq!(session.notice, Some(Notice::HistoryWriteFailed));
        assert_eq!(catalog.written(&path), original);

        session.set_installed_cache("installed.txt".into());
        session.save_installed_cache(&[], &BTreeSet::new(), "today");
        flush(&mut session);
        assert_eq!(session.notice, Some(Notice::CacheWriteFailed));
    }

    #[test]
    fn cache_coalesces_until_taken_and_final_publication_is_the_newest() {
        let pending = PendingCache::default();
        let path = PathBuf::from("installed.txt");
        let cache = |value: &str| InstalledCache {
            checked_at: value.into(),
            ..Default::default()
        };
        assert!(pending.replace(path.clone(), cache("old")));
        assert!(!pending.replace(path.clone(), cache("new")));
        assert_eq!(pending.take().unwrap().1.checked_at, "new");
        assert!(pending.take().is_none());
        let (mut session, catalog, _) = rig();
        session.set_installed_cache(path.clone());
        for index in 0..50 {
            session.save_installed_cache(&[], &BTreeSet::new(), &index.to_string());
        }
        flush(&mut session);
        let written = catalog.written(&path).unwrap();
        assert_eq!(InstalledCache::parse(&written).unwrap().checked_at, "49");
    }
}
