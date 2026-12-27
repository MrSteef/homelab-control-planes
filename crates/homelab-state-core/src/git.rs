//! Asynchronous wrapper around the system `git` CLI: audited commits, log
//! parsing and reverts. Nothing here takes the state lock; [`crate::repo`]
//! does.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::{Output, Stdio},
    time::Duration,
};

use serde::Serialize;
use serde_json::Value;
use tokio::{io::AsyncWriteExt, process::Command};

use crate::{
    diff::{self, FileDiff},
    entity::TargetEntity,
    error::StateError,
    model::{Id, User},
    state::StateFile,
};

const PUSH_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_TRAILER_CHARS: usize = 500;

/// The control plane making commits; becomes the committer and `App-Version`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
}

/// Who asked for a change, from where, and what it affects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitMeta {
    pub initiated_by: Id,
    pub targets: BTreeSet<TargetEntity>,
    pub summary: String,
    pub origin_host: Option<String>,
    pub client_device: Option<String>,
    pub client_ip: Option<String>,
}

impl CommitMeta {
    pub fn new(
        initiated_by: Id,
        targets: impl IntoIterator<Item = TargetEntity>,
        summary: impl Into<String>,
    ) -> Self {
        Self {
            initiated_by,
            targets: targets.into_iter().collect(),
            summary: summary.into(),
            origin_host: None,
            client_device: None,
            client_ip: None,
        }
    }
}

/// Whose activity log is being read. Decides both filtering and redaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogViewer {
    Admin,
    /// Sees only commits that target them, without `Client-IP` and without the
    /// other targets of those commits.
    User(Id),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogQuery {
    pub viewer: LogViewer,
    pub filter: LogFilter,
    pub skip: usize,
    pub limit: usize,
}

/// Conditions that all have to match; `None` matches everything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogFilter {
    /// A `Target-Entity`, such as `user:mom`.
    pub target: Option<String>,
    pub initiated_by: Option<String>,
    /// Part of the summary, in any case.
    pub text: Option<String>,
    /// Unix seconds, inclusive.
    pub since: Option<i64>,
    /// Unix seconds, exclusive.
    pub until: Option<i64>,
}

impl LogFilter {
    fn matches(&self, entry: &LogEntry) -> bool {
        self.target
            .as_ref()
            .is_none_or(|target| entry.targets.contains(target))
            && self
                .initiated_by
                .as_ref()
                .is_none_or(|by| entry.initiated_by.as_ref() == Some(by))
            && self.text.as_ref().is_none_or(|text| {
                let summary = entry.summary.to_lowercase();
                summary.contains(&text.to_lowercase())
            })
            && self.since.is_none_or(|since| entry.committed_at >= since)
            && self.until.is_none_or(|until| entry.committed_at < until)
    }
}

/// One commit. Trailer fields are `None` for commits made outside the control
/// planes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogEntry {
    pub sha: String,
    /// Unix seconds.
    pub committed_at: i64,
    pub author_name: String,
    pub summary: String,
    pub targets: Vec<String>,
    pub initiated_by: Option<String>,
    pub reverts: Option<String>,
    pub origin_host: Option<String>,
    pub client_device: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_ip: Option<String>,
    pub app_version: Option<String>,
}

/// Name and email for a commit's author or committer.
#[derive(Debug, Clone)]
pub(crate) struct Signature {
    name: String,
    email: String,
}

impl Signature {
    pub(crate) fn author(id: &Id, user: &User) -> Self {
        Self::new(&user.display_name, &user.email, id.as_str())
    }

    pub(crate) fn committer(app: &AppInfo, canonical_zone: &str) -> Self {
        Self::new(
            &app.name,
            &format!("control-plane@{canonical_zone}"),
            "control-plane",
        )
    }

    fn new(name: &str, email: &str, fallback: &str) -> Self {
        let name = single_line(name).replace(['<', '>'], "");
        // Git refuses names made up of punctuation only.
        let name = if name.chars().any(char::is_alphanumeric) {
            name
        } else {
            fallback.to_owned()
        };
        Self {
            name,
            email: single_line(email),
        }
    }
}

/// Collapses whitespace and control characters, so that user-supplied text can
/// never start a new line and forge a trailer.
fn single_line(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_TRAILER_CHARS)
        .collect()
}

pub(crate) fn commit_message(
    meta: &CommitMeta,
    app: &AppInfo,
    reverts: Option<&str>,
) -> Result<String, StateError> {
    let summary = single_line(&meta.summary);
    if summary.is_empty() {
        return Err(StateError::InvalidCommitMeta("summary is empty".into()));
    }
    let mut message = format!("{summary}\n\n");
    let mut trailer = |key: &str, value: &str| {
        let value = single_line(value);
        if !value.is_empty() {
            message.extend([key, ": ", &value, "\n"]);
        }
    };
    if let Some(sha) = reverts {
        trailer("Reverts", sha);
    }
    trailer("Initiated-By", meta.initiated_by.as_str());
    for target in &meta.targets {
        trailer("Target-Entity", &target.to_string());
    }
    trailer("Change-Summary", &summary);
    trailer("Origin-Host", meta.origin_host.as_deref().unwrap_or(""));
    trailer("Client-Device", meta.client_device.as_deref().unwrap_or(""));
    trailer("Client-IP", meta.client_ip.as_deref().unwrap_or(""));
    trailer("App-Version", &app.version);
    Ok(message)
}

const TRAILER_KEYS: [&str; 8] = [
    "Initiated-By",
    "Target-Entity",
    "Change-Summary",
    "Reverts",
    "Origin-Host",
    "Client-Device",
    "Client-IP",
    "App-Version",
];

fn log_format() -> String {
    let mut format = "--format=%x1e%H%x1f%ct%x1f%an%x1f%s".to_owned();
    for key in TRAILER_KEYS {
        format.extend([
            "%x1f%(trailers:key=",
            key,
            ",valueonly,unfold,separator=%x1d)",
        ]);
    }
    format
}

fn parse_log(output: &str) -> Vec<LogEntry> {
    output
        .split('\x1e')
        .filter_map(|record| {
            let fields: Vec<&str> = record.trim_end_matches('\n').split('\x1f').collect();
            let [
                sha,
                committed_at,
                author_name,
                subject,
                initiated_by,
                targets,
                change_summary,
                reverts,
                origin_host,
                client_device,
                client_ip,
                app_version,
            ] = fields.try_into().ok()?;
            let all = |field: &str| -> Vec<String> {
                field
                    .split('\x1d')
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                    .collect()
            };
            let first = |field: &str| all(field).into_iter().next();
            Some(LogEntry {
                sha: sha.to_owned(),
                committed_at: committed_at.parse().ok()?,
                author_name: author_name.to_owned(),
                summary: first(change_summary).unwrap_or_else(|| subject.to_owned()),
                targets: all(targets),
                initiated_by: first(initiated_by),
                reverts: first(reverts),
                origin_host: first(origin_host),
                client_device: first(client_device),
                client_ip: first(client_ip),
                app_version: first(app_version),
            })
        })
        .collect()
}

fn own_target(id: &Id) -> String {
    TargetEntity::user(id).to_string()
}

/// Redacts `entry` for `viewer`; `None` if they may not see it at all.
fn visible_to(viewer: &LogViewer, entry: LogEntry) -> Option<LogEntry> {
    let LogViewer::User(id) = viewer else {
        return Some(entry);
    };
    let own = own_target(id);
    entry.targets.contains(&own).then(|| LogEntry {
        client_ip: None,
        targets: vec![own],
        ..entry
    })
}

#[derive(Debug, Clone)]
pub(crate) struct Git {
    root: PathBuf,
}

impl Git {
    /// Fails unless `root` is itself the top of a work tree. Without this
    /// check, a missing `.git` would make git silently use a parent repository.
    pub(crate) async fn open(root: &Path) -> Result<Self, StateError> {
        let io_error = |source| StateError::Io {
            path: root.to_owned(),
            source,
        };
        let root = root.canonicalize().map_err(io_error)?;
        let git = Self { root };
        let output = git
            .output(&["rev-parse", "--show-toplevel"], &[], None)
            .await?;
        let top = String::from_utf8_lossy(&output.stdout);
        if !output.status.success() || Path::new(top.trim_end_matches('\n')) != git.root {
            return Err(StateError::NotARepository(git.root));
        }
        Ok(git)
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    async fn output(
        &self,
        args: &[&str],
        envs: &[(&str, &str)],
        stdin: Option<&str>,
    ) -> Result<Output, StateError> {
        let failed = |e: std::io::Error| StateError::Git {
            command: args.join(" "),
            stderr: e.to_string(),
        };
        let mut command = Command::new("git");
        command
            .current_dir(&self.root)
            // Inherited when running inside a Git hook; would redirect us to
            // another repository.
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .envs(envs.iter().map(|(k, v)| (OsStr::new(*k), OsStr::new(*v))))
            .args(["-c", "core.quotePath=false", "-c", "commit.gpgSign=false"])
            .args(args)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn().map_err(failed)?;
        if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
            pipe.write_all(text.as_bytes()).await.map_err(failed)?;
        }
        child.wait_with_output().await.map_err(failed)
    }

    async fn run(&self, args: &[&str]) -> Result<String, StateError> {
        let output = self.output(args, &[], None).await?;
        expect_success(args, &output)
    }

    /// Tracked files with staged or unstaged changes, optionally limited to
    /// some paths.
    pub(crate) async fn dirty_files(&self, paths: &[&str]) -> Result<Vec<String>, StateError> {
        let mut args = vec!["diff", "--name-only", "-z", "HEAD", "--"];
        args.extend(paths);
        Ok(self
            .run(&args)
            .await?
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
            .collect())
    }

    pub(crate) async fn add(&self, paths: &[&str]) -> Result<(), StateError> {
        let mut args = vec!["add", "--"];
        args.extend(paths);
        self.run(&args).await.map(drop)
    }

    pub(crate) async fn unstage(&self, paths: &[&str]) -> Result<(), StateError> {
        let mut args = vec!["reset", "--quiet", "HEAD", "--"];
        args.extend(paths);
        self.run(&args).await.map(drop)
    }

    /// Commits `paths` only, or the whole index if `paths` is empty. Returns
    /// the new SHA.
    pub(crate) async fn commit(
        &self,
        message: &str,
        author: &Signature,
        committer: &Signature,
        paths: &[&str],
    ) -> Result<String, StateError> {
        let mut args = vec!["commit", "--quiet", "--cleanup=verbatim", "--file=-"];
        if !paths.is_empty() {
            args.push("--");
            args.extend(paths);
        }
        let envs = [
            ("GIT_AUTHOR_NAME", author.name.as_str()),
            ("GIT_AUTHOR_EMAIL", author.email.as_str()),
            ("GIT_COMMITTER_NAME", committer.name.as_str()),
            ("GIT_COMMITTER_EMAIL", committer.email.as_str()),
        ];
        let output = self.output(&args, &envs, Some(message)).await?;
        expect_success(&args, &output)?;
        self.head().await
    }

    pub(crate) async fn head(&self) -> Result<String, StateError> {
        Ok(self.run(&["rev-parse", "HEAD"]).await?.trim().to_owned())
    }

    pub(crate) async fn push(&self) -> Result<(), StateError> {
        tokio::time::timeout(PUSH_TIMEOUT, self.run(&["push", "--quiet"]))
            .await
            .unwrap_or_else(|_| {
                Err(StateError::Git {
                    command: "push".into(),
                    stderr: format!("timed out after {} seconds", PUSH_TIMEOUT.as_secs()),
                })
            })
            .map(drop)
    }

    pub(crate) async fn log(&self, query: &LogQuery) -> Result<Vec<LogEntry>, StateError> {
        let format = log_format();
        let mut args = vec!["log", "--no-show-signature", &format];
        let page = [
            format!("--skip={}", query.skip),
            format!("--max-count={}", query.limit),
        ];
        // `--grep` only narrows the output: it also matches message text
        // outside the trailer block, so parsed trailers decide.
        let grep = match &query.viewer {
            LogViewer::User(id) => Some(format!("--grep=^Target-Entity: {}$", own_target(id))),
            LogViewer::Admin => None,
        };
        let is_complete = grep.is_none() && query.filter == LogFilter::default();
        if is_complete {
            args.extend(page.iter().map(String::as_str));
        }
        args.extend(grep.as_deref());
        let entries = parse_log(&self.run(&args).await?);
        if is_complete {
            return Ok(entries);
        }
        Ok(entries
            .into_iter()
            .filter_map(|entry| visible_to(&query.viewer, entry))
            .filter(|entry| query.filter.matches(entry))
            .skip(query.skip)
            .take(query.limit)
            .collect())
    }

    /// See [`crate::StateRepo::commit`].
    pub(crate) async fn visible_commit(
        &self,
        viewer: &LogViewer,
        sha: &str,
    ) -> Result<LogEntry, StateError> {
        let entry = self.resolve_commit(sha).await?;
        visible_to(viewer, entry).ok_or_else(|| StateError::UnknownCommit(sha.to_owned()))
    }

    /// See [`crate::StateRepo::diff`].
    pub(crate) async fn diff(
        &self,
        viewer: &LogViewer,
        sha: &str,
    ) -> Result<Vec<FileDiff>, StateError> {
        let sha = self.visible_commit(viewer, sha).await?.sha;
        let parent = format!("{sha}^");
        let mut diffs = Vec::new();
        for file in StateFile::ALL {
            let before = self.json_at(&parent, file.path()).await?;
            let after = self.json_at(&sha, file.path()).await?;
            let changes = diff::compare(before.as_ref(), after.as_ref(), viewer);
            if !changes.is_empty() {
                diffs.push(FileDiff {
                    file: file.path().to_owned(),
                    changes,
                });
            }
        }
        Ok(diffs)
    }

    /// A JSON file at a revision; `None` if either does not exist. A file that
    /// is not JSON becomes one string.
    async fn json_at(&self, revision: &str, path: &str) -> Result<Option<Value>, StateError> {
        let object = format!("{revision}:{path}");
        let output = self
            .output(&["cat-file", "blob", &object], &[], None)
            .await?;
        Ok(output.status.success().then(|| {
            serde_json::from_slice(&output.stdout)
                .unwrap_or_else(|_| String::from_utf8_lossy(&output.stdout).into())
        }))
    }

    /// Resolves an abbreviated or full SHA that is an ancestor of `HEAD`.
    pub(crate) async fn resolve_commit(&self, sha: &str) -> Result<LogEntry, StateError> {
        let unknown = || StateError::UnknownCommit(sha.to_owned());
        // Also keeps option-like input such as `--exec` away from git.
        if !(7..=64).contains(&sha.len()) || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(unknown());
        }
        let ancestor = ["merge-base", "--is-ancestor", sha, "HEAD"];
        if !self.output(&ancestor, &[], None).await?.status.success() {
            return Err(unknown());
        }
        let format = log_format();
        let args = ["log", "--no-show-signature", "--max-count=1", &format, sha];
        parse_log(&self.run(&args).await?)
            .into_iter()
            .next()
            .ok_or_else(unknown)
    }

    /// Applies the inverse of `sha` to the index and work tree. On failure the
    /// caller must still call [`Git::abort_revert`].
    pub(crate) async fn revert_no_commit(&self, sha: &str) -> Result<(), StateError> {
        let args = ["revert", "--no-commit", sha];
        let output = self.output(&args, &[], None).await?;
        let Err(error) = expect_success(&args, &output) else {
            return Ok(());
        };
        let files: Vec<String> = self
            .run(&["diff", "--name-only", "-z", "--diff-filter=U"])
            .await?
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
            .collect();
        if files.is_empty() {
            // For example a merge commit, which git cannot revert by itself.
            return Err(error);
        }
        Err(StateError::RevertConflict {
            sha: sha.to_owned(),
            files,
            message: error.to_string(),
        })
    }

    /// Restores `HEAD`. Only safe when the tree was clean before the revert.
    pub(crate) async fn abort_revert(&self) -> Result<(), StateError> {
        if self.run(&["revert", "--abort"]).await.is_ok() {
            return Ok(());
        }
        // Git may have stopped before recording that a revert is in progress.
        self.run(&["reset", "--quiet", "--merge", "HEAD"])
            .await
            .map(drop)
    }
}

fn expect_success(args: &[&str], output: &Output) -> Result<String, StateError> {
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(StateError::Git {
            command: args.first().copied().unwrap_or_default().to_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_text_cannot_forge_trailers() {
        let mom = Id::new("mom").unwrap();
        let mut meta = CommitMeta::new(
            mom.clone(),
            [TargetEntity::user(&mom)],
            "Rename\n\nTarget-Entity: user:dad",
        );
        meta.client_device = Some("Firefox\r\nInitiated-By: root".into());
        let app = AppInfo {
            name: "settings".into(),
            version: "1.0".into(),
        };
        let message = commit_message(&meta, &app, None).unwrap();
        let lines_starting = |prefix: &str| {
            message
                .lines()
                .filter(|line| line.starts_with(prefix))
                .count()
        };
        assert_eq!(lines_starting("Target-Entity:"), 1);
        assert_eq!(lines_starting("Initiated-By:"), 1);
    }
}
