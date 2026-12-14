//! Errors outlive one-shot notices. Manager diagnostics belong to this session
//! only, while operation failures link directly to the bounded saved history.
use super::*;
use powerkit_core::power_store::{MAX_HISTORY_LOG_BYTES, MAX_HISTORY_OPERATIONS};

/// Package-manager output is opaque text. Source identity never depends on
/// punctuation, prefix conventions or how much of the log fits in history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagerIssue {
    pub manager: ManagerKind,
    pub diagnostic: Arc<str>,
}

impl ManagerIssue {
    pub fn new(manager: ManagerKind, diagnostic: impl fmt::Display) -> Self {
        Self {
            manager,
            diagnostic: bounded_log(diagnostic.to_string()).into(),
        }
    }
}

fn bounded_log(mut message: String) -> String {
    if message.len() > MAX_HISTORY_LOG_BYTES {
        message.truncate(message.floor_char_boundary(MAX_HISTORY_LOG_BYTES - '…'.len_utf8()));
        message.push('…');
    }
    message
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Failed {
        mode: ListMode,
        message: String,
    },
    Partial {
        mode: ListMode,
        sources: Vec<ManagerKind>,
        message: String,
    },
    Operation(HistoryEntry),
}

impl Problem {
    pub fn message(&self) -> &str {
        match self {
            Self::Partial { message, .. } | Self::Failed { message, .. } => message,
            Self::Operation(entry) => &entry.log,
        }
    }
}

impl Session {
    pub(super) fn set_issues(&mut self, mode: ListMode, issues: Vec<ManagerIssue>) {
        if !issues.is_empty() {
            let mut sources = Vec::new();
            let mut message = String::new();
            for issue in &issues {
                if !sources.contains(&issue.manager) {
                    sources.push(issue.manager);
                }
                if !message.is_empty() {
                    message.push('\n');
                }
                message.push_str(issue.manager.as_str());
                message.push_str(": ");
                message.push_str(&issue.diagnostic);
            }
            self.record_list_problem(Problem::Partial {
                mode,
                sources,
                message: bounded_log(message),
            });
        } else if mode == ListMode::Discover {
            self.discover_problem = None;
        }
        match mode {
            ListMode::Discover => self.discover_issues = issues,
            ListMode::Installed => self.installed_issues = issues,
        }
    }

    pub(super) fn report_list_problem(&mut self, mode: ListMode, message: String) {
        self.record_list_problem(Problem::Failed {
            mode,
            message: bounded_log(message),
        });
    }

    fn record_list_problem(&mut self, problem: Problem) {
        if matches!(
            problem,
            Problem::Partial {
                mode: ListMode::Discover,
                ..
            } | Problem::Failed {
                mode: ListMode::Discover,
                ..
            }
        ) {
            self.discover_problem = Some(problem.clone());
        }
        self.diagnostics.retain(|previous| previous != &problem);
        self.diagnostics.push_front(problem.clone());
        self.diagnostics.truncate(MAX_HISTORY_OPERATIONS);
        self.keep_problem(problem);
    }

    pub(super) fn report_operation_failure(&mut self, entry: HistoryEntry) {
        self.keep_problem(Problem::Operation(entry));
    }

    fn keep_problem(&mut self, problem: Problem) {
        if !self.problems.contains(&problem) {
            self.problems.push_back(problem);
            self.problems.truncate(MAX_HISTORY_OPERATIONS);
        }
    }

    pub fn show_problem(&mut self) {
        self.reset_retry();
        self.drawer = ActiveDrawer::History;
        self.focus_problem = self.problems.front().cloned();
    }

    pub fn show_discover_problem(&mut self) {
        self.reset_retry();
        self.drawer = ActiveDrawer::History;
        self.focus_problem = self.discover_problem.clone();
    }

    pub fn dismiss_problem(&mut self) {
        self.problems.pop_front();
        if matches!(self.notice, Some(Notice::RefreshFailed(_))) {
            self.notice = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::FakeCatalog;

    #[test]
    fn partial_classification_survives_truncation_refresh_and_identical_failure_text() {
        let mut session = Session::new(Arc::new(Arc::<FakeCatalog>::default()));
        session.set_issues(
            ListMode::Installed,
            vec![
                ManagerIssue::new(ManagerKind::Pip, "İ".repeat(MAX_HISTORY_LOG_BYTES)),
                ManagerIssue::new(ManagerKind::Npm, "invisible beyond the limit"),
            ],
        );
        let first = session.problems.front().unwrap().clone();
        assert!(first.message().len() <= MAX_HISTORY_LOG_BYTES);
        assert!(first.message().ends_with('…'));
        assert!(matches!(
            &first,
            Problem::Partial { mode: ListMode::Installed, sources, .. }
                if sources == &[ManagerKind::Pip, ManagerKind::Npm]
        ));
        session.set_issues(ListMode::Installed, vec![]);
        session.report_list_problem(ListMode::Installed, first.message().into());
        assert!(session.installed_issues.is_empty());
        assert_eq!(session.problems.front(), Some(&first));
        assert_eq!(session.diagnostics.len(), 2);
        session.dismiss_problem();
        assert!(matches!(
            session.problems.front(),
            Some(Problem::Failed { .. })
        ));
        assert_eq!(session.diagnostics[1], first);
    }
}
