//! What a launch asks of PowerKit.
//!
//! PowerKit runs once per user. A second launch (from the Start menu, a
//! script or the file manager's context menu) hands its request to the
//! running instance and exits; the first launch carries out its own. Either
//! way the command line means the same thing, and [`Request::parse`] is the
//! one place that reads it. How a request reaches the running instance is the
//! platform's business.
use crate::fault::Fault;
use powerkit_core::{always_on, media_renamer};
use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Nothing specific: bring the settings window forward.
    Open,
    AlwaysOn(always_on::Request),
    /// Replace the MediaRenamer workspace with these files and folders.
    Rename(Vec<PathBuf>),
}
impl Request {
    /// Reads a command line, with or without the leading executable path.
    ///
    /// `--rename PATH..` names paths inline. `--rename-list FILE` reads a
    /// list, with `-` for the list inherited from Explorer. A rename request
    /// takes precedence over `--always-on`.
    pub fn parse(
        args: &[String],
        mut read_list: impl FnMut(&Path, usize) -> io::Result<Vec<PathBuf>>,
    ) -> Result<Self, Fault> {
        // A stale file command must never launch a different tool.
        if args
            .iter()
            .any(|arg| matches!(arg.as_str(), "--resize" | "--resize-list"))
        {
            return Err(Fault::UnsupportedCommand);
        }
        if let Some(index) = args.iter().position(|arg| arg == "--rename-list") {
            let path = args
                .get(index + 1)
                .filter(|value| !value.is_empty())
                .ok_or(Fault::InvalidFileList)?;
            let paths = read_list(Path::new(path), media_renamer::MAX_BATCH)
                .map_err(|_| Fault::InvalidFileList)?;
            if paths.is_empty() {
                return Err(Fault::InvalidFileList);
            }
            return Ok(Self::Rename(paths));
        }
        if let Some(index) = args.iter().position(|arg| arg == "--rename") {
            let paths = args[index + 1..]
                .iter()
                .take_while(|arg| !arg.starts_with("--"))
                .filter(|arg| !arg.is_empty())
                .map(PathBuf::from)
                .collect();
            return Ok(Self::Rename(paths));
        }
        match always_on::Request::parse(args) {
            Some(request) => Ok(Self::AlwaysOn(request)),
            None if args.iter().any(|arg| arg.starts_with("--always-on")) => {
                Err(Fault::AlwaysOnInvalid)
            }
            None => Ok(Self::Open),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }
    fn parse(items: &[&str]) -> Request {
        Request::parse(&args(items), |_, _| panic!("no list was named")).unwrap()
    }
    fn paths(items: &[&str]) -> Vec<PathBuf> {
        items.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_launch_without_a_request_opens_the_window() {
        assert_eq!(parse(&[]), Request::Open);
        assert_eq!(parse(&["--background"]), Request::Open);
    }

    #[test]
    fn invalid_always_on_arguments_never_open_settings() {
        for items in [
            &["--always-on"][..],
            &["--always-on", "soon"],
            &["--always-on-pid", "0"],
            &["--always-on-until", "0000-00-00T18:30"],
            &["--always-on-until", "24:00"],
            &["--always-on-parent", "--always-on", "on"],
            &["powerkit.exe", "--always-on", "off", "--always-on", "on"],
            &["--always-on-unknown"],
        ] {
            assert_eq!(
                Request::parse(&args(items), |_, _| unreachable!()),
                Err(Fault::AlwaysOnInvalid)
            );
        }
    }

    #[test]
    fn retired_file_commands_never_read_lists_or_start_another_tool() {
        for flag in ["--resize", "--resize-list"] {
            assert_eq!(
                Request::parse(&args(&[flag]), |_, _| unreachable!()),
                Err(Fault::UnsupportedCommand)
            );
            let stale = args(&[flag, "a.jpg", "--rename-list", "b.txt", "--always-on", "90"]);
            assert_eq!(
                Request::parse(&stale, |_, _| unreachable!()),
                Err(Fault::UnsupportedCommand)
            );
        }
    }

    #[test]
    fn rename_arguments_take_files_and_folders() {
        assert_eq!(
            parse(&["--rename", r"C:\a\b.jpg", r"C:\a\photos"]),
            Request::Rename(paths(&[r"C:\a\b.jpg", r"C:\a\photos"]))
        );
        assert_eq!(parse(&["--rename"]), Request::Rename(Vec::new()));
        // A path may start with a single dash; only `--` ends the list.
        assert_eq!(
            parse(&["--rename", "-draft.jpg", "--background"]),
            Request::Rename(paths(&["-draft.jpg"]))
        );
    }

    #[test]
    fn file_lists_use_the_media_renamer_limit() {
        for source in ["n.txt", "-"] {
            let request = Request::parse(&args(&["--rename-list", source]), |path, limit| {
                assert_eq!(path, Path::new(source));
                assert_eq!(limit, media_renamer::MAX_BATCH);
                Ok(paths(&["b.png"]))
            });
            assert_eq!(request, Ok(Request::Rename(paths(&["b.png"]))));
        }
    }

    #[test]
    fn missing_unreadable_or_empty_lists_cannot_become_another_request() {
        assert_eq!(
            Request::parse(&args(&["--rename-list"]), |_, _| unreachable!()),
            Err(Fault::InvalidFileList)
        );
        let list = args(&["--rename-list", "selection.txt"]);
        assert_eq!(
            Request::parse(&list, |_, _| Err(io::ErrorKind::NotFound.into())),
            Err(Fault::InvalidFileList)
        );
        assert_eq!(
            Request::parse(&list, |_, _| Ok(Vec::new())),
            Err(Fault::InvalidFileList)
        );
    }

    #[test]
    fn always_on_requests_pass_through_and_file_requests_win() {
        assert_eq!(
            parse(&["--always-on", "90"]),
            Request::AlwaysOn(always_on::Request::Minutes(90))
        );
        assert_eq!(
            parse(&["--always-on-pid", "4242"]),
            Request::AlwaysOn(always_on::Request::Process(4242))
        );
        assert_eq!(
            parse(&["--always-on-parent"]),
            Request::AlwaysOn(always_on::Request::Parent)
        );
        assert_eq!(
            parse(&[
                r"C:\Program Files\PowerKit\powerkit.exe",
                "--background",
                "--always-on-parent"
            ]),
            Request::AlwaysOn(always_on::Request::Parent)
        );
        assert_eq!(
            parse(&["--always-on-until", "2028-02-29T18:30"]),
            Request::AlwaysOn(always_on::Request::Until(always_on::LocalExpiry {
                year: 2028,
                month: 2,
                day: 29,
                minute_of_day: 1110,
            }))
        );
        assert_eq!(
            parse(&["--always-on", "90", "--rename", "a.jpg"]),
            Request::Rename(paths(&["a.jpg"]))
        );
    }
}
