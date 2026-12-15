//! Explorer reports notification clicks by tray icon, with no per-message
//! identifier. Submit one at a time so a new action cannot steal an old click.
use super::Balloon;
use std::collections::VecDeque;

pub(super) struct Notification {
    pub title: String,
    pub body: String,
    pub kind: Balloon,
}

#[derive(Default)]
pub(super) struct Queue {
    active: Option<Balloon>,
    pending: VecDeque<Notification>,
}

impl Queue {
    pub fn push(&mut self, title: &str, body: &str, kind: Balloon) {
        // Bound pending updates even when Windows suppresses a notification.
        self.pending.retain(|item| {
            !matches!(
                (kind, item.kind),
                (Balloon::Info, Balloon::Info)
                    | (Balloon::AlwaysOnEnding(_), Balloon::AlwaysOnEnding(_))
                    | (Balloon::PowerStoreUpdates, Balloon::PowerStoreUpdates)
            )
        });
        self.pending.push_back(Notification {
            title: title.into(),
            body: body.into(),
            kind,
        });
    }
    pub fn begin(&mut self) -> Option<Notification> {
        if self.active.is_some() {
            return None;
        }
        let next = self.pending.pop_front()?;
        self.active = Some(next.kind);
        Some(next)
    }
    pub fn finish(&mut self) -> Balloon {
        self.active.take().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlapping_notices_keep_the_visible_action_until_dismissed() {
        let mut queue = Queue::default();
        queue.push("", "", Balloon::AlwaysOnEnding(1));
        assert_eq!(queue.begin().unwrap().kind, Balloon::AlwaysOnEnding(1));
        queue.push("", "", Balloon::PowerStoreUpdates);
        queue.push("", "", Balloon::AlwaysOnEnding(2));
        queue.push("", "", Balloon::AlwaysOnEnding(3));
        assert!(queue.begin().is_none());
        assert_eq!(queue.finish(), Balloon::AlwaysOnEnding(1));
        assert_eq!(queue.begin().unwrap().kind, Balloon::PowerStoreUpdates);
        assert_eq!(queue.finish(), Balloon::PowerStoreUpdates);
        assert_eq!(queue.begin().unwrap().kind, Balloon::AlwaysOnEnding(3));
        assert_eq!(queue.finish(), Balloon::AlwaysOnEnding(3));
        assert!(queue.begin().is_none());
    }
}
