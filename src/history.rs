//! Read-only commit history for the vault, loaded from the local git log.

use std::path::Path;
use std::process::{Command, Output};

use chrono::{DateTime, Local};
use thiserror::Error;

/// One commit touching the vault, with its author date and message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// Author date and time in the local timezone.
    pub date: DateTime<Local>,
    /// First line of the commit message.
    pub subject: String,
    /// Remaining message lines after the subject, when present.
    pub body: Option<String>,
}

impl Commit {
    /// Whether the commit has a non-empty body to expand.
    pub fn has_body(&self) -> bool {
        self.body.as_ref().is_some_and(|body| !body.is_empty())
    }
}

/// A failure while reading the vault's commit history.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum HistoryError {
    /// `git` could not be found on `PATH`.
    #[error("git is not available on PATH")]
    GitUnavailable,

    /// The vault directory is not inside a git repository.
    #[error("not a git repository")]
    NotRepository,

    /// A git command failed or returned unexpected output.
    #[error("git log failed: {0}")]
    GitFailed(String),
}

/// Load commits touching `notes_dir` on the current branch, newest first.
///
/// Only read-only local git commands run (`rev-parse` and `git log`); no
/// network access or repository writes happen. An empty repository, or one
/// with no commits touching the vault, returns an empty list.
pub fn load(notes_dir: &Path) -> Result<Vec<Commit>, HistoryError> {
    load_with_git("git", notes_dir)
}

fn load_with_git(program: &str, notes_dir: &Path) -> Result<Vec<Commit>, HistoryError> {
    let repo = run(program, notes_dir, &["rev-parse", "--git-dir"])?;
    if !repo.status.success() {
        return Err(HistoryError::NotRepository);
    }

    let head = run(
        program,
        notes_dir,
        &["rev-parse", "--verify", "--quiet", "HEAD"],
    )?;
    if !head.status.success() {
        // An unborn HEAD means the repository has no commits yet.
        return Ok(Vec::new());
    }

    let log = run(
        program,
        notes_dir,
        &[
            "log",
            "-z",
            "--no-color",
            "--format=%at%x00%B",
            "HEAD",
            "--",
            ".",
        ],
    )?;
    if !log.status.success() {
        let stderr = String::from_utf8_lossy(&log.stderr);
        let message = stderr.trim();
        let message = if message.is_empty() {
            format!("git exited with {}", log.status)
        } else {
            message.lines().next().unwrap_or(message).to_owned()
        };
        return Err(HistoryError::GitFailed(message));
    }

    parse_log(&log.stdout)
}

fn run(program: &str, dir: &Path, args: &[&str]) -> Result<Output, HistoryError> {
    Command::new(program)
        .arg("--no-pager")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => HistoryError::GitUnavailable,
            _ => HistoryError::GitFailed(error.to_string()),
        })
}

fn parse_log(bytes: &[u8]) -> Result<Vec<Commit>, HistoryError> {
    let mut parts = bytes.split(|&byte| byte == 0);
    let mut commits = Vec::new();
    while let Some(raw_time) = parts.next() {
        if raw_time.is_empty() {
            break;
        }
        let Some(raw_message) = parts.next() else {
            return Err(HistoryError::GitFailed(
                "unexpected git log output".to_owned(),
            ));
        };

        let timestamp: i64 = std::str::from_utf8(raw_time)
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .ok_or_else(|| HistoryError::GitFailed("invalid commit date".to_owned()))?;
        let date = DateTime::from_timestamp(timestamp, 0)
            .map(|date| date.with_timezone(&Local))
            .ok_or_else(|| HistoryError::GitFailed("invalid commit date".to_owned()))?;

        let message = String::from_utf8_lossy(raw_message);
        let (subject, body) = split_message(&message);
        commits.push(Commit {
            date,
            subject,
            body,
        });
    }
    Ok(commits)
}

fn split_message(raw: &str) -> (String, Option<String>) {
    let message = sanitize_message(raw);
    let message = message.trim_end_matches(['\n', ' ']);
    let mut lines = message.splitn(2, '\n');
    let subject = lines.next().unwrap_or("").trim().to_owned();
    let body = lines
        .next()
        .unwrap_or("")
        .trim_start_matches('\n')
        .trim_end_matches(['\n', ' ']);
    let body = (!body.is_empty()).then(|| body.to_owned());
    (subject, body)
}

fn sanitize_message(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\r' if chars.peek() == Some(&'\n') => {}
            '\r' => out.push('\n'),
            '\n' => out.push('\n'),
            '\t' => out.push(' '),
            character if character.is_control() => {}
            character => out.push(character),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn splits_subject_and_body_preserving_line_breaks() {
        let message = "Add history\n\nFirst paragraph.\nSecond line.\n\nLast paragraph.\n";
        let (subject, body) = split_message(message);

        assert_eq!(subject, "Add history");
        assert_eq!(
            body.as_deref(),
            Some("First paragraph.\nSecond line.\n\nLast paragraph.")
        );
    }

    #[test]
    fn a_subject_only_message_has_no_body() {
        let (subject, body) = split_message("One liner\n");

        assert_eq!(subject, "One liner");
        assert_eq!(body, None);
    }

    #[test]
    fn control_characters_are_removed_from_messages() {
        let (subject, body) = split_message("Clean\x1b[31m title\n\nBody\x07 text\twith tab");

        assert_eq!(subject, "Clean[31m title");
        assert_eq!(body.as_deref(), Some("Body text with tab"));
    }

    #[test]
    fn parses_nul_delimited_log_output() {
        let output = b"1700000000\x00subject\n\nbody\n\x001700000001\x00second\n\x00";

        let commits = parse_log(output).expect("parse log");

        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].subject, "subject");
        assert_eq!(commits[0].body.as_deref(), Some("body"));
        assert_eq!(commits[1].subject, "second");
        assert_eq!(commits[1].body, None);
    }

    #[test]
    fn empty_output_yields_no_commits() {
        assert!(parse_log(b"").expect("parse").is_empty());
    }

    fn git(dir: &Path, args: &[&str]) -> bool {
        Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .is_ok_and(|output| output.status.success())
    }

    fn init_repo(dir: &Path) {
        assert!(git(dir, &["init", "-q"]), "git init");
        assert!(git(dir, &["config", "user.email", "test@example.com"]));
        assert!(git(dir, &["config", "user.name", "Test"]));
    }

    fn commit_all(dir: &Path, file: &str, contents: &str, subject: &str, body: Option<&str>) {
        let path = dir.join(file);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(&path, contents).expect("write file");
        assert!(git(dir, &["add", file]));
        let message = match body {
            Some(body) => format!("{subject}\n\n{body}"),
            None => subject.to_owned(),
        };
        let message_path = dir.join(".git/TEST_MESSAGE");
        std::fs::write(&message_path, message).expect("write message");
        assert!(git(
            dir,
            &[
                "commit",
                "-q",
                "-F",
                message_path.to_str().expect("utf8 path")
            ]
        ));
    }

    fn git_available() -> bool {
        Command::new("git")
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    }

    #[test]
    fn missing_git_binary_is_reported() {
        let temp = tempfile::tempdir().expect("temp dir");

        let result = load_with_git("naskah-git-that-does-not-exist", temp.path());

        assert_eq!(result, Err(HistoryError::GitUnavailable));
    }

    #[test]
    fn directory_outside_a_repository_is_an_error() {
        if !git_available() {
            return;
        }
        let temp = tempfile::tempdir().expect("temp dir");

        let result = load(temp.path());

        assert_eq!(result, Err(HistoryError::NotRepository));
    }

    #[test]
    fn empty_repository_and_untouched_vault_are_empty() {
        if !git_available() {
            return;
        }
        let temp = tempfile::tempdir().expect("temp dir");
        let repo = temp.path().join("repo");
        let notes = repo.join("notes");
        std::fs::create_dir_all(&notes).expect("create notes");
        init_repo(&repo);

        assert_eq!(load(&notes), Ok(Vec::new()));

        commit_all(&repo, "outside.md", "x\n", "outside the vault", None);
        assert_eq!(load(&notes), Ok(Vec::new()));
    }

    #[test]
    fn loads_vault_commits_newest_first_with_subject_and_body() {
        if !git_available() {
            return;
        }
        let temp = tempfile::tempdir().expect("temp dir");
        let repo = temp.path().join("repo");
        let notes = repo.join("notes");
        std::fs::create_dir_all(&notes).expect("create notes");
        init_repo(&repo);

        commit_all(&repo, "outside.md", "one\n", "outside commit", None);
        commit_all(
            &repo,
            "notes/first.md",
            "first\n",
            "First note",
            Some("Body line one\nBody line two"),
        );
        commit_all(&repo, "notes/second.md", "second\n", "Second note", None);

        let commits = load(&notes).expect("load history");

        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].subject, "Second note");
        assert_eq!(commits[0].body, None);
        assert_eq!(commits[1].subject, "First note");
        assert_eq!(
            commits[1].body.as_deref(),
            Some("Body line one\nBody line two")
        );
    }

    fn snapshot_tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            let mut entries: Vec<_> = std::fs::read_dir(dir)
                .expect("read dir")
                .map(|entry| entry.expect("entry").path())
                .collect();
            entries.sort();
            for path in entries {
                if path.is_dir() {
                    walk(root, &path, out);
                } else {
                    let relative = path.strip_prefix(root).expect("relative").to_path_buf();
                    let bytes = std::fs::read(&path).expect("read file");
                    out.push((relative, bytes));
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, dir, &mut out);
        out
    }

    #[test]
    fn load_does_not_modify_the_repository() {
        if !git_available() {
            return;
        }
        let temp = tempfile::tempdir().expect("temp dir");
        let repo = temp.path().join("repo");
        std::fs::create_dir_all(&repo).expect("create repo");
        init_repo(&repo);
        commit_all(&repo, "note.md", "one\n", "Read only", Some("Body"));

        let before = snapshot_tree(&repo.join(".git"));
        let commits = load(&repo).expect("load history");
        let after = snapshot_tree(&repo.join(".git"));

        assert_eq!(commits.len(), 1);
        assert_eq!(before, after);
    }

    #[test]
    fn only_commits_on_the_current_branch_are_included() {
        if !git_available() {
            return;
        }
        let temp = tempfile::tempdir().expect("temp dir");
        let repo = temp.path().join("repo");
        std::fs::create_dir_all(&repo).expect("create repo");
        init_repo(&repo);
        commit_all(&repo, "main.md", "main\n", "Main commit", None);
        let branch_output = Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .output()
            .expect("branch");
        let main_branch = String::from_utf8(branch_output.stdout)
            .expect("utf8")
            .trim()
            .to_owned();

        assert!(git(&repo, &["checkout", "-q", "-b", "feature"]));
        commit_all(&repo, "feature.md", "feature\n", "Feature commit", None);
        assert!(git(&repo, &["checkout", "-q", &main_branch]));
        commit_all(&repo, "later.md", "later\n", "Later main commit", None);

        let commits = load(&repo).expect("load history");
        let subjects: Vec<&str> = commits
            .iter()
            .map(|commit| commit.subject.as_str())
            .collect();

        assert_eq!(subjects, ["Later main commit", "Main commit"]);
    }
}
