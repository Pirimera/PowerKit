//! Errors outlive one-shot notices. Manager diagnostics belong to this session
//! only, while operation failures link directly to the bounded saved history.
use super::*;
use powerkit_core::power_store::{MAX_HISTORY_LOG_BYTES, MAX_HISTORY_OPERATIONS};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub message: String,
    pub name: String,
    pub kind: Option<OperationKind>,
    pub entry: Option<HistoryEntry>,
}

impl Session {
    pub(super) fn set_issues(&mut self, mode: ListMode, issues: Vec<String>) {
        if !issues.is_empty() {
            self.report_list_problem(mode, issues.join("\n"));
        }
        match mode {
            ListMode::Discover => self.discover_issues = issues,
            ListMode::Installed => self.installed_issues = issues,
        }
    }

    pub(super) fn report_list_problem(&mut self, mode: ListMode, mut message: String) {
        if message.len() > MAX_HISTORY_LOG_BYTES {
            message.truncate(message.floor_char_boundary(MAX_HISTORY_LOG_BYTES - '…'.len_utf8()));
            message.push('…');
        }
        let problem = Problem {
            message,
            name: String::new(),
            kind: None,
            entry: None,
        };
        if mode == ListMode::Discover {
            self.discover_problem = Some(problem.clone());
        }
        self.diagnostics.retain(|previous| previous != &problem);
        self.diagnostics.push_front(problem.clone());
        self.diagnostics.truncate(MAX_HISTORY_OPERATIONS);
        self.keep_problem(problem);
    }

    pub(super) fn report_operation_failure(&mut self, entry: HistoryEntry) {
        self.keep_problem(Problem {
            message: entry.log.clone(),
            name: entry.name.clone(),
            kind: Some(entry.kind),
            entry: Some(entry),
        });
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
