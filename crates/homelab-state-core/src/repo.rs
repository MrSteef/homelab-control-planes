//! Locked access to a `homelab-state` clone.

use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    canonical::write_atomic,
    diff::FileDiff,
    entity::{EntityEtag, EntityKey, TargetEntity, absent_etag, compute_etags},
    error::StateError,
    git::{AppInfo, CommitMeta, Git, LogEntry, LogQuery, LogViewer, Signature, commit_message},
    model::User,
    state::{HomelabState, StateFile},
};

/// Advisory lock shared by every process that touches the repository.
pub const LOCK_FILE: &str = ".homelab-state.lock";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateRepoConfig {
    pub path: PathBuf,
    /// Run `git push` after every commit.
    pub auto_push: bool,
    pub app: AppInfo,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is not set")]
    Missing(&'static str),
    #[error("{name} must be \"true\" or \"false\", not {value:?}")]
    NotABoolean { name: &'static str, value: String },
}

impl StateRepoConfig {
    /// Reads `STATE_REPO_PATH` and `GIT_AUTO_PUSH` (default `false`).
    ///
    /// # Errors
    ///
    /// If `STATE_REPO_PATH` is missing or `GIT_AUTO_PUSH` is not a boolean.
    pub fn from_env(app: AppInfo) -> Result<Self, ConfigError> {
        Self::from_lookup(app, |name| env::var(name).ok())
    }

    /// # Errors
    ///
    /// If `STATE_REPO_PATH` is missing or `GIT_AUTO_PUSH` is not a boolean.
    pub fn from_lookup(
        app: AppInfo,
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, ConfigError> {
        let path = lookup("STATE_REPO_PATH")
            .filter(|path| !path.is_empty())
            .ok_or(ConfigError::Missing("STATE_REPO_PATH"))?;
        let auto_push = match lookup("GIT_AUTO_PUSH").as_deref() {
            None | Some("" | "false") => false,
            Some("true") => true,
            Some(value) => {
                return Err(ConfigError::NotABoolean {
                    name: "GIT_AUTO_PUSH",
                    value: value.to_owned(),
                });
            }
        };
        Ok(Self {
            path: path.into(),
            auto_push,
            app,
        })
    }
}

/// A consistent read of all five files, with an `ETag` per entity.
#[derive(Debug, Clone, PartialEq)]
pub struct StateSnapshot {
    pub state: HomelabState,
    etags: BTreeMap<EntityKey, String>,
}

impl StateSnapshot {
    /// # Errors
    ///
    /// If an entity cannot be represented as JSON.
    pub fn new(state: HomelabState) -> Result<Self, StateError> {
        let etags = compute_etags(&state)?;
        Ok(Self { state, etags })
    }

    #[must_use]
    pub const fn etags(&self) -> &BTreeMap<EntityKey, String> {
        &self.etags
    }

    /// The version to send along with an edit form for `entity`. Entities that
    /// do not exist (yet) have a fixed "absent" `ETag`.
    ///
    /// # Errors
    ///
    /// Never in practice; hashing is fallible because serialization is.
    pub fn etag(&self, entity: EntityKey) -> Result<EntityEtag, StateError> {
        let etag = match self.etags.get(&entity) {
            Some(etag) => etag.clone(),
            None => absent_etag()?,
        };
        Ok(EntityEtag { entity, etag })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushStatus {
    /// Auto-push is off, or there was nothing to commit.
    Skipped,
    Pushed,
    /// The commit is safe locally and goes out with the next push.
    Failed(String),
}

/// Result of a successful mutation or revert.
#[derive(Debug, Clone)]
pub struct Mutation<T> {
    pub value: T,
    /// `None` if the mutation left every file unchanged.
    pub commit: Option<String>,
    pub push: PushStatus,
    pub snapshot: StateSnapshot,
}

/// Handle to one clone. Cheap to clone and share between requests.
#[derive(Debug, Clone)]
pub struct StateRepo {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    git: Git,
    auto_push: bool,
    app: AppInfo,
}

#[derive(Clone, Copy)]
enum LockMode {
    Shared,
    Exclusive,
}

/// Holds the `flock` until dropped. The descriptor is close-on-exec, so `git`
/// children do not inherit it.
struct LockGuard(#[expect(dead_code, reason = "held for its Drop")] File);

impl StateRepo {
    /// # Errors
    ///
    /// [`StateError::NotARepository`] unless the path is the root of a work tree.
    pub async fn open(config: StateRepoConfig) -> Result<Self, StateError> {
        Ok(Self {
            inner: Arc::new(Inner {
                git: Git::open(&config.path).await?,
                auto_push: config.auto_push,
                app: config.app,
            }),
        })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        self.inner.git.root()
    }

    /// Loads all five files under `LOCK_SH`.
    ///
    /// Cross-file invariants are not checked, so that a clone broken by a
    /// manual edit can still be displayed and repaired. Call
    /// [`HomelabState::validate`] where that matters.
    ///
    /// # Errors
    ///
    /// If the lock cannot be taken, or a file cannot be read or parsed.
    pub async fn read_snapshot(&self) -> Result<StateSnapshot, StateError> {
        let root = self.path().to_owned();
        blocking(move || {
            let _lock = lock(&root, LockMode::Shared)?;
            StateSnapshot::new(HomelabState::load(&root)?)
        })
        .await
    }

    /// Applies `mutation` to a fresh copy of the state and commits the result.
    ///
    /// Under `LOCK_EX` this re-reads all files, checks `expected` (only that
    /// one entity, so unrelated commits never cause a conflict), runs
    /// `mutation`, validates everything, replaces the changed files and
    /// commits them. On any error the repository is left as it was.
    ///
    /// `mutation` may adjust the commit metadata, because the affected users
    /// of a cascade are only known once it has run.
    ///
    /// The work runs in its own task: dropping the returned future, as a web
    /// server does when a client disconnects, does not interrupt it halfway.
    ///
    /// # Errors
    ///
    /// [`StateError::Conflict`], [`StateError::Validation`] or
    /// [`StateError::DirtyWorkTree`]; whatever `mutation` returns; or an I/O or
    /// Git failure.
    pub async fn mutate<T, F>(
        &self,
        expected: Option<EntityEtag>,
        mutation: F,
        meta: CommitMeta,
    ) -> Result<Mutation<T>, StateError>
    where
        T: Send + 'static,
        F: FnOnce(&mut HomelabState, &mut CommitMeta) -> Result<T, StateError> + Send + 'static,
    {
        let inner = Arc::clone(&self.inner);
        detached(async move { inner.mutate(expected, mutation, meta).await }).await
    }

    /// Reverts one commit, as an admin.
    ///
    /// Under `LOCK_EX` this applies `git revert --no-commit`, then strictly
    /// parses and validates all five files. The result is either committed with
    /// a `Reverts` trailer, or aborted with [`StateError::RevertConflict`],
    /// [`StateError::RevertInvalid`] or [`StateError::RevertEmpty`]. Targets of
    /// the original commit are added to `meta`, so the revert shows up in the
    /// same activity logs.
    ///
    /// # Errors
    ///
    /// The aborts above, [`StateError::AdminRequired`],
    /// [`StateError::UnknownCommit`], or an I/O or Git failure.
    pub async fn revert(&self, sha: &str, meta: CommitMeta) -> Result<Mutation<()>, StateError> {
        let inner = Arc::clone(&self.inner);
        let sha = sha.to_owned();
        detached(async move { inner.revert(&sha, meta).await }).await
    }

    /// Newest first, filtered and redacted for `query.viewer`.
    ///
    /// # Errors
    ///
    /// If `git log` fails.
    pub async fn log(&self, query: &LogQuery) -> Result<Vec<LogEntry>, StateError> {
        self.inner.git.log(query).await
    }

    /// One commit, redacted for `viewer`.
    ///
    /// # Errors
    ///
    /// Like [`StateRepo::diff`].
    pub async fn commit(&self, viewer: &LogViewer, sha: &str) -> Result<LogEntry, StateError> {
        self.inner.git.visible_commit(viewer, sha).await
    }

    /// What one commit changed. Files without a visible change are left out.
    ///
    /// # Errors
    ///
    /// [`StateError::UnknownCommit`], also if `viewer` is a user that the
    /// commit does not target; or a Git failure.
    pub async fn diff(&self, viewer: &LogViewer, sha: &str) -> Result<Vec<FileDiff>, StateError> {
        self.inner.git.diff(viewer, sha).await
    }
}

impl Inner {
    async fn lock_exclusive(&self) -> Result<LockGuard, StateError> {
        let root = self.git.root().to_owned();
        blocking(move || lock(&root, LockMode::Exclusive)).await
    }

    async fn load(&self) -> Result<HomelabState, StateError> {
        let root = self.git.root().to_owned();
        blocking(move || HomelabState::load(&root)).await
    }

    async fn ensure_clean(&self, paths: &[&str]) -> Result<(), StateError> {
        let dirty = self.git.dirty_files(paths).await?;
        if dirty.is_empty() {
            Ok(())
        } else {
            Err(StateError::DirtyWorkTree(dirty))
        }
    }

    fn signatures(
        &self,
        before: &HomelabState,
        after: &HomelabState,
        meta: &CommitMeta,
    ) -> Result<(Signature, Signature), StateError> {
        // Looked up in the old state, so that deleting yourself still works.
        let id = &meta.initiated_by;
        let user = before.access.users.get(id).ok_or_else(|| {
            StateError::InvalidCommitMeta(format!("initiating user {id} does not exist"))
        })?;
        let zone = &after.system.domains.zones.canonical;
        Ok((
            Signature::author(id, user),
            Signature::committer(&self.app, zone),
        ))
    }

    async fn mutate<T, F>(
        &self,
        expected: Option<EntityEtag>,
        mutation: F,
        mut meta: CommitMeta,
    ) -> Result<Mutation<T>, StateError>
    where
        F: FnOnce(&mut HomelabState, &mut CommitMeta) -> Result<T, StateError>,
    {
        let _lock = self.lock_exclusive().await?;
        self.ensure_clean(&StateFile::ALL.map(StateFile::path))
            .await?;
        let before = StateSnapshot::new(self.load().await?)?;
        if let Some(expected) = expected {
            let actual = before.etag(expected.entity.clone())?;
            if actual != expected {
                return Err(StateError::Conflict {
                    entity: expected.entity,
                    expected: expected.etag,
                    actual: actual.etag,
                });
            }
        }

        let mut state = before.state.clone();
        let value = mutation(&mut state, &mut meta)?;
        state.validate()?;
        let changed = state.changed_files(&before.state)?;
        let snapshot = StateSnapshot::new(state)?;
        if changed.is_empty() {
            return Ok(Mutation {
                value,
                commit: None,
                push: PushStatus::Skipped,
                snapshot,
            });
        }

        // Everything that can fail without touching the disk comes first.
        if meta.targets.is_empty() {
            return Err(StateError::InvalidCommitMeta("no target entity".into()));
        }
        let message = commit_message(&meta, &self.app, None)?;
        let (author, committer) = self.signatures(&before.state, &snapshot.state, &meta)?;

        let paths: Vec<&str> = changed.keys().map(|file| file.path()).collect();
        let originals = self.write_files(changed).await?;
        let result = async {
            self.git.add(&paths).await?;
            self.git.commit(&message, &author, &committer, &paths).await
        }
        .await;
        let commit = match result {
            Ok(sha) => sha,
            Err(error) => {
                self.roll_back(originals, &paths).await;
                return Err(error);
            }
        };
        Ok(Mutation {
            value,
            commit: Some(commit),
            push: self.push().await,
            snapshot,
        })
    }

    /// Replaces the given files and returns their previous bytes. If one write
    /// fails, the earlier ones are undone.
    async fn write_files(
        &self,
        files: BTreeMap<StateFile, String>,
    ) -> Result<Vec<(PathBuf, Vec<u8>)>, StateError> {
        let root = self.git.root().to_owned();
        blocking(move || {
            let mut originals = Vec::new();
            for (file, json) in files {
                let path = root.join(file.path());
                let result = fs::read(&path).and_then(|original| {
                    write_atomic(&path, json.as_bytes(), 0o644)?;
                    Ok(original)
                });
                match result {
                    Ok(original) => originals.push((path, original)),
                    Err(source) => {
                        restore(&originals);
                        return Err(StateError::Io { path, source });
                    }
                }
            }
            Ok(originals)
        })
        .await
    }

    async fn roll_back(&self, originals: Vec<(PathBuf, Vec<u8>)>, paths: &[&str]) {
        let restored = blocking(move || {
            restore(&originals);
            Ok(())
        })
        .await;
        if let Err(error) = restored.and(self.git.unstage(paths).await) {
            tracing::error!(%error, "could not fully roll back a failed commit");
        }
    }

    async fn push(&self) -> PushStatus {
        if !self.auto_push {
            return PushStatus::Skipped;
        }
        match self.git.push().await {
            Ok(()) => PushStatus::Pushed,
            Err(error) => {
                tracing::warn!(%error, "commit was created but not pushed");
                PushStatus::Failed(error.to_string())
            }
        }
    }

    async fn revert(&self, sha: &str, mut meta: CommitMeta) -> Result<Mutation<()>, StateError> {
        let _lock = self.lock_exclusive().await?;
        // Aborting a revert resets the whole index, not just `data/`.
        self.ensure_clean(&[]).await?;
        let before = self.load().await?;
        let is_admin = before
            .access
            .users
            .get(&meta.initiated_by)
            .is_some_and(User::is_active_admin);
        if !is_admin {
            return Err(StateError::AdminRequired);
        }

        let original = self.git.resolve_commit(sha).await?;
        let sha = original.sha.as_str();
        let original_targets: BTreeSet<TargetEntity> = original
            .targets
            .iter()
            .filter_map(|target| target.parse::<EntityKey>().ok())
            .map(TargetEntity::from)
            .collect();
        meta.targets.extend(original_targets);
        let message = commit_message(&meta, &self.app, Some(sha))?;

        match self.apply_revert(sha, &before, &meta, &message).await {
            Ok((commit, snapshot)) => Ok(Mutation {
                value: (),
                commit: Some(commit),
                push: self.push().await,
                snapshot,
            }),
            Err(error) => {
                self.git.abort_revert().await?;
                Err(error)
            }
        }
    }

    /// On error, the caller aborts the revert.
    async fn apply_revert(
        &self,
        sha: &str,
        before: &HomelabState,
        meta: &CommitMeta,
        message: &str,
    ) -> Result<(String, StateSnapshot), StateError> {
        self.git.revert_no_commit(sha).await?;
        let reverted = self.git.dirty_files(&[]).await?;
        if reverted.is_empty() {
            return Err(StateError::RevertEmpty {
                sha: sha.to_owned(),
            });
        }
        let invalid = |source: StateError| StateError::RevertInvalid {
            sha: sha.to_owned(),
            source: Box::new(source),
        };
        let state = self.load().await.map_err(invalid)?;
        state.validate().map_err(|e| invalid(e.into()))?;

        // A textual merge can produce valid JSON that is not canonical.
        let mut canonical = BTreeMap::new();
        for file in StateFile::ALL {
            if reverted.iter().any(|path| path == file.path()) {
                canonical.insert(file, state.to_json(file)?);
            }
        }
        let paths: Vec<&str> = canonical.keys().map(|file| file.path()).collect();
        if !paths.is_empty() {
            self.write_files(canonical).await?;
            self.git.add(&paths).await?;
        }

        let (author, committer) = self.signatures(before, &state, meta)?;
        let snapshot = StateSnapshot::new(state)?;
        let commit = self.git.commit(message, &author, &committer, &[]).await?;
        Ok((commit, snapshot))
    }
}

fn restore(originals: &[(PathBuf, Vec<u8>)]) {
    for (path, contents) in originals {
        if let Err(error) = write_atomic(path, contents, 0o644) {
            tracing::error!(path = %path.display(), %error, "could not restore state file");
        }
    }
}

fn lock(root: &Path, mode: LockMode) -> Result<LockGuard, StateError> {
    let path = root.join(LOCK_FILE);
    let acquire = || -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        loop {
            let locked = match mode {
                LockMode::Shared => file.lock_shared(),
                LockMode::Exclusive => file.lock(),
            };
            match locked {
                Ok(()) => return Ok(file),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    };
    acquire()
        .map(LockGuard)
        .map_err(|source| StateError::Io { path, source })
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, StateError> + Send + 'static,
) -> Result<T, StateError> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|e| Err(StateError::Task(e.to_string())))
}

async fn detached<T: Send + 'static>(
    work: impl Future<Output = Result<T, StateError>> + Send + 'static,
) -> Result<T, StateError> {
    tokio::spawn(work)
        .await
        .unwrap_or_else(|e| Err(StateError::Task(e.to_string())))
}
