//! Locking, `ETags`, commits, the activity log and reverts, against real
//! repositories.

use std::{
    env, fs,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

use homelab_state_core::{
    CommitMeta, EntityKey, LogFilter, LogQuery, LogViewer, Rule, StateError, StateFile, StateRepo,
    StateRepoConfig,
    cascade::CascadeMode,
    model::{SettingValue, Theme, UserRole},
    repo::{LOCK_FILE, PushStatus},
};

use crate::support::{app, git, id, meta, open, seed};

const ROUNDS: u8 = 5;

fn user(name: &str) -> EntityKey {
    EntityKey::User(id(name))
}

fn log_for(viewer: LogViewer) -> LogQuery {
    LogQuery {
        viewer,
        filter: LogFilter::default(),
        skip: 0,
        limit: 100,
    }
}

async fn rename(repo: &StateRepo, who: &str, name: &str) -> String {
    let (who, name) = (id(who), name.to_owned());
    let meta = meta(
        "stefan",
        &[EntityKey::User(who.clone())],
        &format!("Rename {who} to {name}"),
    );
    repo.mutate(
        None,
        move |state, _| {
            state.access.users.get_mut(&who).unwrap().display_name = name;
            Ok(())
        },
        meta,
    )
    .await
    .unwrap()
    .commit
    .unwrap()
}

/// Tracked files match `HEAD` and no revert is pending.
fn assert_clean_at(dir: &Path, head: &str) {
    assert_eq!(git(dir, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(dir, &["status", "--porcelain"]), "");
    assert!(!dir.join(".git/REVERT_HEAD").exists());
}

#[tokio::test]
async fn commit_has_exact_identity_and_trailers() {
    let dir = seed();
    let repo = open(dir.path()).await;
    let mut meta = meta("stefan", &[], "Switch family theme to light");
    meta.origin_host = Some("settings.family.com".into());
    meta.client_device = Some("Firefox on Linux".into());
    meta.client_ip = Some("203.0.113.7".into());
    let result = repo
        .mutate(
            None,
            |state, meta| {
                let outcome = state.settings.cascade(
                    &state.access,
                    &id("family"),
                    SettingValue::Theme(Theme::Light),
                    CascadeMode::SyncBase,
                )?;
                meta.targets.extend(outcome.targets);
                Ok(())
            },
            meta,
        )
        .await
        .unwrap();
    let sha = result.commit.unwrap();
    assert_eq!(result.push, PushStatus::Skipped);
    assert_eq!(repo.read_snapshot().await.unwrap(), result.snapshot);

    assert_eq!(
        git(
            dir.path(),
            &["show", "-s", "--format=%an <%ae>|%cn <%ce>", &sha]
        ),
        "Stefan <stefan@family.com>|Homelab Settings <control-plane@family.com>"
    );
    assert_eq!(
        git(dir.path(), &["show", "-s", "--format=%B", &sha]),
        "Switch family theme to light\n\n\
         Initiated-By: stefan\n\
         Target-Entity: user:brother\n\
         Target-Entity: user:stefan\n\
         Target-Entity: settings-profile:family\n\
         Change-Summary: Switch family theme to light\n\
         Origin-Host: settings.family.com\n\
         Client-Device: Firefox on Linux\n\
         Client-IP: 203.0.113.7\n\
         App-Version: 0.1.0+test"
    );
    assert_eq!(
        git(dir.path(), &["show", "--format=", "--name-only", &sha]),
        "data/settings.json"
    );
    assert_clean_at(dir.path(), &sha);

    // The same trailers come back out of the log parser.
    let log = repo.log(&log_for(LogViewer::Admin)).await.unwrap();
    assert_eq!(log.len(), 2);
    let entry = &log[0];
    assert_eq!(entry.sha, sha);
    assert_eq!(entry.author_name, "Stefan");
    assert_eq!(entry.summary, "Switch family theme to light");
    assert_eq!(
        entry.targets,
        ["user:brother", "user:stefan", "settings-profile:family"]
    );
    assert_eq!(entry.initiated_by.as_deref(), Some("stefan"));
    assert_eq!(entry.origin_host.as_deref(), Some("settings.family.com"));
    assert_eq!(entry.client_device.as_deref(), Some("Firefox on Linux"));
    assert_eq!(entry.client_ip.as_deref(), Some("203.0.113.7"));
    assert_eq!(entry.app_version.as_deref(), Some("0.1.0+test"));
    // The seed commit has no trailers and still parses.
    assert_eq!(log[1].summary, "Seed development state from fixtures/valid");
    assert_eq!(log[1].initiated_by, None);
}

#[tokio::test]
async fn non_admin_log_is_filtered_and_has_no_client_ip() {
    let dir = seed();
    let repo = open(dir.path()).await;
    for (number, targets) in [
        vec![user("mom")],
        vec![user("stefan")],
        vec![
            user("mom"),
            user("stefan"),
            EntityKey::SettingsProfile(id("family")),
        ],
        vec![EntityKey::Group(id("family"))],
    ]
    .into_iter()
    .enumerate()
    {
        let mut meta = meta("stefan", &targets, &format!("Change {number}"));
        meta.client_ip = Some("203.0.113.7".into());
        repo.mutate(
            None,
            move |state, _| {
                let group = state.access.groups.get_mut("family").unwrap();
                group.display_name = format!("Family {number}");
                Ok(())
            },
            meta,
        )
        .await
        .unwrap();
    }
    // Mentions mom's target in its text, but not as a trailer.
    fs::write(dir.path().join("notes"), "x").unwrap();
    git(dir.path(), &["add", "notes"]);
    let message = "Notes\n\nTarget-Entity: user:mom\n\nis what a trailer looks like.";
    git(dir.path(), &["commit", "-qm", message]);

    let mom = LogViewer::User(id("mom"));
    let log = repo.log(&log_for(mom.clone())).await.unwrap();
    let summaries: Vec<_> = log.iter().map(|entry| entry.summary.as_str()).collect();
    assert_eq!(summaries, ["Change 2", "Change 0"]);
    for entry in &log {
        assert_eq!(entry.client_ip, None);
        assert_eq!(entry.targets, ["user:mom"]);
    }
    let json = serde_json::to_string(&log).unwrap();
    assert!(
        !json.contains("203.0.113.7") && !json.contains("client_ip"),
        "{json}"
    );

    let page = repo
        .log(&LogQuery {
            skip: 1,
            limit: 1,
            ..log_for(mom)
        })
        .await
        .unwrap();
    assert_eq!(page[0].summary, "Change 0");
    // A prefix of another ID is not a match.
    let log = repo.log(&log_for(LogViewer::User(id("mo")))).await.unwrap();
    assert_eq!(log, Vec::new());

    let admin = repo.log(&log_for(LogViewer::Admin)).await.unwrap();
    assert_eq!(admin.len(), 6);
    assert_eq!(admin[1].client_ip.as_deref(), Some("203.0.113.7"));
}

#[tokio::test]
async fn admins_can_filter_the_log() {
    let dir = seed();
    let repo = open(dir.path()).await;
    rename(&repo, "mom", "Mother").await;
    rename(&repo, "brother", "Bro").await;
    let found = async |viewer: LogViewer, filter: LogFilter| -> Vec<String> {
        let query = LogQuery {
            filter,
            ..log_for(viewer)
        };
        let log = repo.log(&query).await.unwrap();
        log.into_iter().map(|entry| entry.summary).collect()
    };
    let (mother, bro) = ("Rename mom to Mother", "Rename brother to Bro");
    let filters = [
        (
            LogFilter {
                target: Some("user:mom".into()),
                ..LogFilter::default()
            },
            vec![mother],
        ),
        (
            LogFilter {
                initiated_by: Some("stefan".into()),
                text: Some("rename BRO".into()),
                ..LogFilter::default()
            },
            vec![bro],
        ),
        (
            LogFilter {
                initiated_by: Some("mom".into()),
                ..LogFilter::default()
            },
            vec![],
        ),
        (
            LogFilter {
                since: Some(0),
                until: Some(1),
                ..LogFilter::default()
            },
            vec![],
        ),
    ];
    for (filter, expected) in filters {
        assert_eq!(found(LogViewer::Admin, filter).await, expected);
    }
    // A filter never widens what a user sees.
    let filter = LogFilter {
        target: Some("user:brother".into()),
        ..LogFilter::default()
    };
    let mom = LogViewer::User(id("mom"));
    assert_eq!(found(mom, filter).await, Vec::<String>::new());
}

#[tokio::test]
async fn diffs_show_users_only_their_own_entries() {
    let dir = seed();
    let repo = open(dir.path()).await;
    let change = repo
        .mutate(
            None,
            |state, _| {
                for who in ["mom", "stefan"] {
                    let user = state.access.users.get_mut(who).unwrap();
                    user.features.photos = !user.features.photos;
                }
                state.system.maintenance.nix_gc_older_than_days = 7;
                Ok(())
            },
            meta("stefan", &[user("mom"), user("stefan")], "Toggle photos"),
        )
        .await
        .unwrap();
    let sha = change.commit.unwrap();

    let paths = async |viewer: LogViewer| -> Vec<String> {
        let diff = repo.diff(&viewer, &sha).await.unwrap();
        let changes = diff.iter().flat_map(|file| &file.changes);
        changes.map(|change| change.path.join(".")).collect()
    };
    let mom = LogViewer::User(id("mom"));
    assert_eq!(paths(mom.clone()).await, ["users.mom.features.photos"]);
    assert_eq!(
        paths(LogViewer::Admin).await,
        [
            "maintenance.nix_gc_older_than_days",
            "users.mom.features.photos",
            "users.stefan.features.photos",
        ]
    );
    let brother = LogViewer::User(id("brother"));
    let hidden = repo.diff(&brother, &sha).await;
    assert!(
        matches!(hidden, Err(StateError::UnknownCommit(_))),
        "{hidden:?}"
    );

    // The first commit has no parent: everything is new.
    let first = git(dir.path(), &["rev-list", "--max-parents=0", "HEAD"]);
    let diff = repo.diff(&LogViewer::Admin, &first).await.unwrap();
    assert_eq!(diff.len(), 5);
    assert_eq!(diff[0].changes[0].before, None);
}

#[tokio::test]
async fn etag_conflicts_only_on_the_same_entity() {
    let dir = seed();
    let repo = open(dir.path()).await;
    let form = repo.read_snapshot().await.unwrap();
    rename(&repo, "mom", "Mother").await;

    // Same file, other entity; and another file's entry for the same person.
    for entity in [user("brother"), EntityKey::AppsUser(id("mom"))] {
        repo.mutate(
            Some(form.etag(entity.clone()).unwrap()),
            |_, _| Ok(()),
            meta("stefan", &[entity], "No conflict"),
        )
        .await
        .unwrap();
    }

    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    let stale = form.etag(user("mom")).unwrap();
    let result = repo
        .mutate(
            Some(stale.clone()),
            |_, _| -> Result<(), _> { panic!("must not run on a conflict") },
            meta("stefan", &[user("mom")], "Conflict"),
        )
        .await;
    match result.unwrap_err() {
        StateError::Conflict {
            entity, expected, ..
        } => {
            assert_eq!(entity, user("mom"));
            assert_eq!(expected, stale.etag);
        }
        other => panic!("{other}"),
    }
    assert_clean_at(dir.path(), &head);
}

#[tokio::test]
async fn absent_etag_detects_a_concurrent_creation() {
    let dir = seed();
    let repo = open(dir.path()).await;
    let brother = EntityKey::SettingsUser(id("brother"));
    let absent = repo
        .read_snapshot()
        .await
        .unwrap()
        .etag(brother.clone())
        .unwrap();
    let create = || {
        repo.mutate(
            Some(absent.clone()),
            |state, _| {
                state.settings.materialize_user(&id("brother"))?;
                Ok(())
            },
            meta("brother", std::slice::from_ref(&brother), "Save settings"),
        )
    };
    create().await.unwrap();
    assert!(matches!(create().await, Err(StateError::Conflict { .. })));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_writes_to_different_files_never_conflict() {
    let dir = seed();
    let entities = [
        user("mom"),
        EntityKey::SettingsUser(id("mom")),
        EntityKey::AppsProfile(id("developer")),
        EntityKey::Project(id("mail-guard")),
    ];
    for round in 0..ROUNDS {
        // All forms are rendered from the same snapshot, then submitted at once.
        let form = open(dir.path()).await.read_snapshot().await.unwrap();
        let mut tasks = tokio::task::JoinSet::new();
        for entity in entities.clone() {
            // Separate handles, as in separate processes.
            let repo = open(dir.path()).await;
            let expected = form.etag(entity.clone()).unwrap();
            let meta = meta(
                "stefan",
                std::slice::from_ref(&entity),
                &format!("Round {round}"),
            );
            tasks.spawn(async move {
                let label = format!("Round {round}");
                let edit = move |state: &mut homelab_state_core::HomelabState,
                                 _: &mut CommitMeta| {
                    match &entity {
                        EntityKey::User(id) => {
                            state.access.users.get_mut(id).unwrap().display_name = label;
                        }
                        EntityKey::SettingsUser(id) => {
                            let user = state.settings.users.get_mut(id).unwrap();
                            user.overrides.ui_scale = Some(f64::from(round).mul_add(0.25, 1.0));
                        }
                        EntityKey::AppsProfile(id) => {
                            state.apps.profiles.get_mut(id).unwrap().display_name = label;
                        }
                        EntityKey::Project(id) => {
                            state.projects.projects.get_mut(id).unwrap().description = label;
                        }
                        _ => panic!("not one of the test's entities"),
                    }
                    Ok(())
                };
                repo.mutate(Some(expected), edit, meta).await
            });
        }
        while let Some(result) = tasks.join_next().await {
            let mutation = result.unwrap().expect("unrelated writes must not conflict");
            assert!(mutation.commit.is_some());
        }
    }
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    assert_clean_at(dir.path(), &head);
    let count = git(dir.path(), &["rev-list", "--count", "HEAD"]);
    assert_eq!(
        count,
        (1 + usize::from(ROUNDS) * entities.len()).to_string()
    );
}

const CHILD_REPO: &str = "HOMELAB_TEST_CHILD_REPO";
const CHILD_FILE: &str = "HOMELAB_TEST_CHILD_FILE";
const CHILD_WRITES: u32 = 5;

/// Not a test by itself: the body of the child processes started below.
#[tokio::test]
async fn child_writer() {
    let (Ok(path), Ok(file)) = (env::var(CHILD_REPO), env::var(CHILD_FILE)) else {
        return;
    };
    let repo = open(Path::new(&path)).await;
    let entity = match file.as_str() {
        "access" => user("mom"),
        "apps" => EntityKey::AppsProfile(id("family")),
        "projects" => EntityKey::Project(id("mail-guard")),
        _ => panic!("not one of the test's entities"),
    };
    for number in 0..CHILD_WRITES {
        let form = repo.read_snapshot().await.unwrap();
        let target = entity.clone();
        repo.mutate(
            Some(form.etag(entity.clone()).unwrap()),
            move |state, _| {
                let label = format!("Write {number}");
                match &target {
                    EntityKey::User(id) => {
                        state.access.users.get_mut(id).unwrap().display_name = label;
                    }
                    EntityKey::AppsProfile(id) => {
                        state.apps.profiles.get_mut(id).unwrap().display_name = label;
                    }
                    EntityKey::Project(id) => {
                        state.projects.projects.get_mut(id).unwrap().display_name = label;
                    }
                    _ => panic!("not one of the test's entities"),
                }
                Ok(())
            },
            meta(
                "stefan",
                std::slice::from_ref(&entity),
                &format!("{file} {number}"),
            ),
        )
        .await
        .unwrap();
    }
}

/// One process per control plane, each writing its own file and always sending
/// `ETags`. None may see a conflict, and no commit may be lost.
#[test]
fn separate_processes_write_without_false_conflicts() {
    let dir = seed();
    let children: Vec<_> = ["access", "apps", "projects"]
        .into_iter()
        .map(|file| {
            Command::new(env::current_exe().unwrap())
                .args(["--exact", "repository::child_writer", "--nocapture"])
                .env(CHILD_REPO, dir.path())
                .env(CHILD_FILE, file)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let count = git(dir.path(), &["rev-list", "--count", "HEAD"]);
    assert_eq!(count, (1 + 3 * CHILD_WRITES).to_string());
    assert_eq!(git(dir.path(), &["status", "--porcelain"]), "");
}

#[tokio::test]
async fn lock_modes_are_honoured_across_processes() {
    let dir = seed();
    let repo = open(dir.path()).await;
    repo.read_snapshot().await.unwrap();

    // Has another process hold the lock until its stdin closes.
    let hold = |mode: &str| {
        let mut child = Command::new("flock")
            .args([mode, LOCK_FILE, "-c", "echo held; cat"])
            .current_dir(dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut ready = [0; 5];
        std::io::Read::read_exact(child.stdout.as_mut().unwrap(), &mut ready).unwrap();
        child
    };
    let release = |mut child: std::process::Child| {
        drop(child.stdin.take());
        child.wait().unwrap();
    };
    let blocked = Duration::from_millis(300);

    let shared = hold("--shared");
    repo.read_snapshot().await.expect("readers share the lock");
    let write = rename(&repo, "mom", "Mother");
    tokio::pin!(write);
    assert!(tokio::time::timeout(blocked, &mut write).await.is_err());
    release(shared);
    write.await;

    let exclusive = hold("--exclusive");
    let read = repo.read_snapshot();
    tokio::pin!(read);
    assert!(tokio::time::timeout(blocked, &mut read).await.is_err());
    release(exclusive);
    read.await.unwrap();
}

#[tokio::test]
async fn invalid_or_failing_mutations_change_nothing() {
    let dir = seed();
    let repo = open(dir.path()).await;
    let head = git(dir.path(), &["rev-parse", "HEAD"]);

    let result = repo
        .mutate(
            None,
            |state, _| {
                state.access.users.get_mut("stefan").unwrap().role = UserRole::User;
                Ok(())
            },
            meta("stefan", &[user("stefan")], "Demote the last admin"),
        )
        .await;
    let error = result.unwrap_err();
    assert!(
        matches!(&error, StateError::Validation(errors) if errors.has(Rule::NoActiveAdmin)),
        "{error}"
    );

    let touch = |state: &mut homelab_state_core::HomelabState, _: &mut CommitMeta| {
        state.access.groups.get_mut("family").unwrap().display_name = "X".into();
        Ok(())
    };
    for bad in [
        meta("stefan", &[], "No target"),
        meta("stefan", &[user("mom")], " \n "),
        meta("ghost", &[user("mom")], "Unknown initiator"),
    ] {
        let error = repo.mutate(None, touch, bad).await.unwrap_err();
        assert!(matches!(error, StateError::InvalidCommitMeta(_)), "{error}");
    }

    // If git itself refuses, the already renamed files are put back.
    let hook = dir.path().join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    fs::set_permissions(&hook, mode).unwrap();
    let error = repo
        .mutate(None, touch, meta("stefan", &[user("mom")], "Hook"))
        .await
        .unwrap_err();
    assert!(matches!(error, StateError::Git { .. }), "{error}");
    assert_clean_at(dir.path(), &head);
}

#[tokio::test]
async fn unchanged_state_makes_no_commit() {
    let dir = seed();
    let repo = open(dir.path()).await;
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    let result = repo
        .mutate(None, |_, _| Ok(42), meta("stefan", &[], "Nothing"))
        .await
        .unwrap();
    assert_eq!((result.value, result.commit), (42, None));
    assert_clean_at(dir.path(), &head);
}

#[tokio::test]
async fn hand_edits_are_never_swept_into_a_commit() {
    let dir = seed();
    let repo = open(dir.path()).await;
    // Staged changes elsewhere in the repository stay staged and uncommitted.
    fs::write(dir.path().join("flake.nix"), "{}").unwrap();
    git(dir.path(), &["add", "flake.nix"]);
    let sha = rename(&repo, "mom", "Mother").await;
    assert_eq!(
        git(dir.path(), &["show", "--format=", "--name-only", &sha]),
        "data/access.json"
    );
    assert_eq!(git(dir.path(), &["status", "--porcelain"]), "A  flake.nix");

    // Uncommitted edits to state files block writes.
    let path = dir.path().join(StateFile::Access.path());
    let edited = fs::read_to_string(&path).unwrap().replace("Mother", "Mama");
    fs::write(&path, &edited).unwrap();
    let error = repo
        .mutate(None, |_, _| Ok(()), meta("stefan", &[user("mom")], "x"))
        .await
        .unwrap_err();
    assert!(
        matches!(&error, StateError::DirtyWorkTree(files) if files == &["data/access.json"]),
        "{error}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);
}

#[tokio::test]
async fn a_dropped_request_still_finishes_its_commit() {
    let dir = seed();
    let repo = open(dir.path()).await;
    {
        let request = rename(&repo, "mom", "Mother");
        tokio::pin!(request);
        let _ = tokio::time::timeout(Duration::from_millis(1), &mut request).await;
    }
    // Waits for the lock, so it runs after the abandoned mutation.
    let snapshot = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let snapshot = repo.read_snapshot().await.unwrap();
            if snapshot.state.access.users["mom"].display_name == "Mother" {
                break snapshot;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    snapshot.state.validate().unwrap();
}

#[tokio::test]
async fn auto_push_updates_the_remote_and_tolerates_its_absence() {
    let dir = seed();
    let remote = tempfile::tempdir().unwrap();
    git(
        remote.path(),
        &["init", "--quiet", "--bare", "--initial-branch=main"],
    );
    let repo = StateRepo::open(StateRepoConfig {
        path: dir.path().to_owned(),
        auto_push: true,
        app: app(),
    })
    .await
    .unwrap();
    let write = |name: &'static str| {
        repo.mutate(
            None,
            move |state, _| {
                state.access.users.get_mut("mom").unwrap().display_name = name.into();
                Ok(())
            },
            meta("stefan", &[user("mom")], "Rename"),
        )
    };

    let offline = write("One").await.unwrap();
    assert!(offline.commit.is_some());
    assert!(matches!(offline.push, PushStatus::Failed(_)));

    let url = remote.path().to_str().unwrap();
    git(dir.path(), &["remote", "add", "origin", url]);
    git(
        dir.path(),
        &["push", "--quiet", "--set-upstream", "origin", "main"],
    );
    let online = write("Two").await.unwrap();
    assert_eq!(online.push, PushStatus::Pushed);
    assert_eq!(
        git(remote.path(), &["rev-parse", "main"]),
        online.commit.unwrap()
    );
}

#[tokio::test]
async fn clean_revert_is_validated_and_audited() {
    let dir = seed();
    let repo = open(dir.path()).await;
    let original = repo.read_snapshot().await.unwrap();
    let sha = rename(&repo, "mom", "Mother").await;
    // An unrelated later change must survive the revert.
    let theme = |state: &mut homelab_state_core::HomelabState, _: &mut CommitMeta| {
        state.settings.users.get_mut("mom").unwrap().overrides.theme = Some(Theme::Dark);
        Ok(())
    };
    repo.mutate(None, theme, meta("mom", &[user("mom")], "Dark theme"))
        .await
        .unwrap();

    // Abbreviated SHAs work; the original's targets carry over.
    let result = repo
        .revert(sha.get(..10).unwrap(), meta("stefan", &[], "Undo rename"))
        .await
        .unwrap();
    let state = &result.snapshot.state;
    assert_eq!(state.access, original.state.access);
    assert_eq!(
        state.settings.users["mom"].overrides.theme,
        Some(Theme::Dark)
    );
    assert_clean_at(dir.path(), &result.commit.unwrap());

    let log = repo
        .log(&log_for(LogViewer::User(id("mom"))))
        .await
        .unwrap();
    assert_eq!(log[0].reverts.as_deref(), Some(sha.as_str()));
    assert_eq!(log[0].initiated_by.as_deref(), Some("stefan"));
    assert_eq!(log[0].summary, "Undo rename");

    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    let again = repo.revert(&sha, meta("stefan", &[], "Undo again")).await;
    assert!(
        matches!(again, Err(StateError::RevertEmpty { .. })),
        "{again:?}"
    );
    assert_clean_at(dir.path(), &head);
}

#[tokio::test]
async fn invariant_breaking_revert_is_aborted() {
    let dir = seed();
    let repo = open(dir.path()).await;
    let set_role = |who: &'static str, role: UserRole| {
        repo.mutate(
            None,
            move |state, _| {
                state.access.users.get_mut(who).unwrap().role = role;
                Ok(())
            },
            meta("stefan", &[user(who)], "Change role"),
        )
    };
    let promoted = set_role("mom", UserRole::Admin)
        .await
        .unwrap()
        .commit
        .unwrap();
    let head = set_role("stefan", UserRole::User)
        .await
        .unwrap()
        .commit
        .unwrap();

    // Applies cleanly as text, but would leave nobody as admin.
    let error = repo
        .revert(&promoted, meta("mom", &[], "Undo promotion"))
        .await
        .unwrap_err();
    match &error {
        StateError::RevertInvalid { source, .. } => assert!(
            matches!(&**source, StateError::Validation(errors) if errors.has(Rule::NoActiveAdmin)),
            "{error}"
        ),
        _ => panic!("{error}"),
    }
    assert_clean_at(dir.path(), &head);

    // Reverting the seed commit would delete the files altogether.
    let seed_commit = git(dir.path(), &["rev-list", "--max-parents=0", "HEAD"]);
    let error = repo
        .revert(&seed_commit, meta("mom", &[], "Undo all"))
        .await;
    assert!(error.is_err());
    assert_clean_at(dir.path(), &head);

    // The repository is still usable.
    rename(&repo, "brother", "Bro").await;
}

#[tokio::test]
async fn conflicting_revert_is_aborted() {
    let dir = seed();
    let repo = open(dir.path()).await;
    let first = rename(&repo, "mom", "Mother").await;
    let head = rename(&repo, "mom", "Mama").await;
    let error = repo
        .revert(&first, meta("stefan", &[], "Undo"))
        .await
        .unwrap_err();
    assert!(
        matches!(&error, StateError::RevertConflict { files, .. } if files == &["data/access.json"]),
        "{error}"
    );
    assert_clean_at(dir.path(), &head);
}

#[tokio::test]
async fn revert_requires_an_admin_and_a_known_commit() {
    let dir = seed();
    let repo = open(dir.path()).await;
    let sha = rename(&repo, "mom", "Mother").await;
    for who in ["mom", "ghost"] {
        let error = repo.revert(&sha, meta(who, &[], "Undo")).await.unwrap_err();
        assert!(matches!(error, StateError::AdminRequired), "{error}");
    }
    for bad in ["HEAD", "--exec=id", "", "deadbeefdeadbeef"] {
        let error = repo
            .revert(bad, meta("stefan", &[], "Undo"))
            .await
            .unwrap_err();
        assert!(
            matches!(error, StateError::UnknownCommit(_)),
            "{bad}: {error}"
        );
    }
    assert_clean_at(dir.path(), &sha);
}

#[tokio::test]
async fn a_folder_inside_another_repository_is_refused() {
    let dir = seed();
    let nested = dir.path().join("data");
    let result = StateRepo::open(StateRepoConfig {
        path: nested,
        auto_push: false,
        app: app(),
    })
    .await;
    assert!(matches!(result, Err(StateError::NotARepository(_))));
}

#[test]
fn seed_script_refuses_to_overwrite() {
    let script = crate::support::workspace_root().join("scripts/seed-dev-state.sh");
    let run = |args: &[&str]| Command::new(&script).args(args).output().unwrap().status;
    let seeded = seed();
    let path = seeded.path().to_str().unwrap();
    assert!(!run(&[path]).success());
    assert!(run(&["--force", path]).success());

    let foreign = tempfile::tempdir().unwrap();
    fs::write(foreign.path().join("precious"), "x").unwrap();
    assert!(!run(&["--force", foreign.path().to_str().unwrap()]).success());
    assert!(foreign.path().join("precious").exists());
}

#[test]
fn configuration_comes_from_the_environment() {
    let load = |push: Option<&str>, path: Option<&str>| {
        StateRepoConfig::from_lookup(app(), |name| match name {
            "STATE_REPO_PATH" => path.map(str::to_owned),
            "GIT_AUTO_PUSH" => push.map(str::to_owned),
            _ => None,
        })
    };
    assert!(!load(None, Some("/x")).unwrap().auto_push);
    assert!(load(Some("true"), Some("/x")).unwrap().auto_push);
    assert!(load(Some("yes"), Some("/x")).is_err());
    assert!(load(None, None).is_err());
}
