//! In-memory fallback icons stay separate from package-manager metadata and disk inventory.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

enum IconMessage {
    Assign {
        cancelled: Arc<AtomicBool>,
        urls: BTreeMap<PackageKey, String>,
    },
    Ready,
}

/// A stable channel lets an already-started manifest download notify a new
/// view, even if the database preference changed while it was decoding.
pub(super) struct Logos {
    enabled: bool,
    database: BTreeMap<PackageKey, String>,
    cancelled: Arc<AtomicBool>,
    sender: mpsc::Sender<IconMessage>,
    receiver: Receiver<IconMessage>,
}

impl Default for Logos {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            enabled: false,
            database: BTreeMap::new(),
            cancelled: Arc::default(),
            sender,
            receiver,
        }
    }
}

impl Logos {
    pub(super) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl Drop for Logos {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Session {
    pub fn set_remote_icons(&mut self, enabled: bool) {
        if self.logos.enabled != enabled {
            self.logos.enabled = enabled;
            self.logos.database.clear();
            self.start_icon_load();
        }
    }

    pub(super) fn package_icon(&self, row: &PackageSummary) -> Option<Arc<[u8]>> {
        if let Some(location) = row.icon.as_deref() {
            let icon = self.catalog.cached_icon(location);
            if icon.is_some() || is_http_url(location) {
                return icon;
            }
        }
        let url = self.logos.database.get(&row.key)?;
        self.catalog.cached_icon(url)
    }

    pub(super) fn start_icon_load(&mut self) {
        self.logos.cancel();
        let mut wanted = Vec::new();
        let mut downloads = Vec::new();
        for row in self
            .installed_packages
            .iter()
            .chain(&self.discover_packages)
        {
            if let Some(url) = row.icon.as_deref().filter(|url| is_http_url(url)) {
                downloads.push(url.to_owned());
            } else if self.logos.enabled
                && row
                    .icon
                    .as_deref()
                    .and_then(|path| self.catalog.cached_icon(path))
                    .is_none()
            {
                // A local DisplayIcon may have failed to decode. Request a
                // fallback without replacing the manager's original path.
                let mut missing = row.clone();
                missing.icon = None;
                wanted.push(missing);
            }
        }
        if wanted.is_empty() {
            self.logos.database.clear();
            if downloads.is_empty() {
                return;
            }
        }
        self.logos.cancelled = Arc::default();
        let cancelled = self.logos.cancelled.clone();
        let sender = self.logos.sender.clone();
        let catalog = self.catalog.clone();
        std::thread::spawn(move || {
            if !wanted.is_empty() && !cancelled.load(Ordering::Acquire) {
                let urls = catalog.resolve_icons(&wanted);
                if cancelled.load(Ordering::Acquire) {
                    return;
                }
                downloads.extend(urls.iter().map(|(_, url)| url.clone()));
                let _ = sender.send(IconMessage::Assign {
                    cancelled: cancelled.clone(),
                    urls: urls.into_iter().collect(),
                });
            }
            if !downloads.is_empty() {
                catalog.fetch_current_icons(&downloads, &cancelled, &|| {
                    let _ = sender.send(IconMessage::Ready);
                });
            }
        });
    }

    pub(super) fn poll_icons(&mut self) -> bool {
        let mut changed = false;
        for message in self.logos.receiver.try_iter() {
            match message {
                IconMessage::Assign { cancelled, urls } => {
                    if self.logos.enabled && !cancelled.load(Ordering::Acquire) {
                        self.logos.database = urls;
                        changed = true;
                    }
                }
                IconMessage::Ready => changed = true,
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_database_assignment_is_discarded_even_after_reenabling() {
        let mut session = Session::new(Arc::new(Arc::new(crate::testkit::FakeCatalog::default())));
        let cancelled = session.logos.cancelled.clone();
        session.set_remote_icons(true);
        session.set_remote_icons(false);
        session.set_remote_icons(true);
        assert!(cancelled.load(Ordering::Acquire));
        session
            .logos
            .sender
            .send(IconMessage::Assign {
                cancelled,
                urls: BTreeMap::from([(
                    PackageKey::new(ManagerKind::WinGet, "winget", "A"),
                    "old".into(),
                )]),
            })
            .unwrap();
        assert!(!session.poll_icons());
        assert!(session.logos.database.is_empty());
    }
}
