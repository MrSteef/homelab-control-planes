//! Every documented invalid state, applied to the valid fixtures as JSON.

use std::fs;

use homelab_state_core::{
    HomelabState, Rule, StateError, StateFile, guards,
    model::{EnvironmentName, Id, NasAccess},
    orphans::{find_orphans, prune_orphans},
};
use serde_json::{Value, json};

use crate::support::{fixture_dir, fixture_state, id};

/// Loads the fixtures with `edit` applied to one file.
fn load_with(file: StateFile, edit: impl FnOnce(&mut Value)) -> Result<HomelabState, StateError> {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("data")).unwrap();
    for other in StateFile::ALL {
        fs::copy(
            fixture_dir().join(other.path()),
            dir.path().join(other.path()),
        )
        .unwrap();
    }
    let path = dir.path().join(file.path());
    let mut value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    edit(&mut value);
    fs::write(&path, value.to_string()).unwrap();
    HomelabState::load(dir.path())
}

/// Sets the value at a JSON pointer whose parent must exist.
fn set(pointer: &'static str, new: Value) -> impl FnOnce(&mut Value) {
    move |value| {
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        let parent = value.pointer_mut(parent).expect(pointer);
        match parent {
            Value::Object(map) => {
                map.insert(key.to_owned(), new);
            }
            Value::Array(items) => items[key.parse::<usize>().unwrap()] = new,
            _ => panic!("{pointer} is not in a container"),
        }
    }
}

fn remove(pointer: &'static str) -> impl FnOnce(&mut Value) {
    move |value| {
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        let removed = value
            .pointer_mut(parent)
            .and_then(Value::as_object_mut)
            .and_then(|map| map.remove(key));
        assert!(removed.is_some(), "{pointer} does not exist");
    }
}

#[track_caller]
fn assert_violates(rule: Rule, file: StateFile, edit: impl FnOnce(&mut Value)) {
    let errors = load_with(file, edit)
        .expect("should parse")
        .validate()
        .expect_err("should be invalid");
    assert!(errors.has(rule), "expected {rule:?}, got: {errors}");
}

#[track_caller]
fn assert_accepted(file: StateFile, edit: impl FnOnce(&mut Value)) {
    load_with(file, edit).unwrap().validate().unwrap();
}

#[track_caller]
fn assert_unparsable(file: StateFile, edit: impl FnOnce(&mut Value)) {
    match load_with(file, edit) {
        Err(StateError::Parse { file: failed, .. }) => assert_eq!(failed, file),
        other => panic!("expected a parse error, got {other:?}"),
    }
}

use StateFile::{Access, Apps, Projects, Settings, System};

const MAIL_SERVICE: &str = "/projects/home-dashboard/internal_bindings/mail_service";

fn domains(canonical: &str, additional: &[&str]) -> Value {
    json!({ "canonical": canonical, "additional": additional })
}

#[test]
fn unknown_or_missing_schema_versions_are_rejected_in_every_file() {
    for file in StateFile::ALL {
        for edit in [json!(2), json!(0), json!("1"), Value::Null] {
            let error = load_with(file, set("/schema_version", edit)).unwrap_err();
            assert!(
                matches!(error, StateError::UnsupportedSchemaVersion { file: f, .. } if f == file),
                "{error}"
            );
        }
        let error = load_with(file, remove("/schema_version")).unwrap_err();
        assert!(matches!(error, StateError::UnsupportedSchemaVersion { .. }));
    }
}

#[test]
fn impossible_enum_combinations_do_not_parse() {
    // Devices
    assert_unparsable(System, remove("/devices/server/lan_ip"));
    assert_unparsable(System, set("/devices/server/lan_ip", Value::Null));
    assert_unparsable(
        System,
        set("/devices/chromebook-livingroom/lan_ip", json!("10.0.0.1")),
    );
    assert_unparsable(System, set("/devices/server/role", json!("router")));
    // Inboxes
    assert_unparsable(
        Access,
        set("/users/brother/inboxes/0/provider", json!({"type": "imap"})),
    );
    assert_unparsable(
        Access,
        set(
            "/users/mom/inboxes/0/provider",
            json!({"type": "gmail", "host": "imap.gmail.com"}),
        ),
    );
    // Project kinds
    assert_unparsable(
        Projects,
        set("/projects/moms-garden-blog/ecosystem_roles", json!([])),
    );
    assert_unparsable(
        Projects,
        set("/projects/mail-guard/php_version", json!("8.3")),
    );
    assert_unparsable(
        Projects,
        set("/projects/moms-garden-blog/kind", json!("word_press")),
    );
    assert_unparsable(Projects, remove("/projects/mail-guard/repo"));
    // Repositories
    assert_unparsable(
        Projects,
        set(
            "/projects/mail-guard/repo",
            json!({"mode": "github_primary", "repo": "stefan/mail-guard"}),
        ),
    );
    // Environments
    assert_unparsable(
        Projects,
        set(
            "/projects/game-stats/staging",
            json!({"state": "initial", "branch": "main"}),
        ),
    );
    assert_unparsable(Projects, remove("/projects/mail-guard/production/domains"));
    assert_unparsable(
        Projects,
        set("/projects/moms-garden-blog/staging/branch", json!("main")),
    );
    // Exposure
    assert_unparsable(
        Projects,
        set(
            "/projects/moms-garden-blog/production/exposure",
            json!({"type": "cloudflare_public", "allowed_users": ["mom"]}),
        ),
    );
    assert_unparsable(
        Projects,
        set(
            "/projects/mail-guard/staging/exposure",
            json!({"type": "internal_only"}),
        ),
    );
}

#[test]
fn unknown_fields_and_null_overrides_do_not_parse() {
    assert_unparsable(
        System,
        set("/domains/services/wiki", domains("wiki.family.com", &[])),
    );
    assert_unparsable(System, set("/hostname", json!("x")));
    assert_unparsable(Access, set("/users/mom/features/gaming", json!(true)));
    assert_unparsable(Access, remove("/users/mom/features/nas"));
    assert_unparsable(Settings, set("/users/mom/overrides/browser", Value::Null));
    assert_unparsable(Settings, set("/users/mom/overrides/font", json!("Inter")));
    assert_unparsable(Settings, set("/users/mom/base/theme", json!("blue")));
    assert_unparsable(Settings, set("/users/mom/base/browser", json!("safari")));
}

#[test]
fn ids_are_checked() {
    for bad in [
        "",
        "Mom",
        "1mom",
        "-mom",
        "mom_x",
        "mom.x",
        "møm",
        &"a".repeat(33),
    ] {
        assert!(Id::new(bad).is_err(), "{bad:?}");
    }
    assert!(Id::new("a".repeat(32)).is_ok());

    for reserved in [
        "root", "admin", "default", "system", "shared", "users", "projects", "all",
    ] {
        for (file, map, template) in [
            (Access, "users", "grandpa"),
            (Access, "groups", "friends"),
            (Projects, "projects", "game-stats"),
        ] {
            assert_violates(Rule::ReservedId, file, |value| {
                let mut copy = value[map][template].clone();
                if map == "users" {
                    copy["email"] = json!("someone@family.com");
                }
                value[map][reserved] = copy;
            });
        }
    }
    // Reserved words are fine for everything else.
    assert_accepted(Settings, |value| {
        value["profiles"]["default"] = value["profiles"]["family"].clone();
    });
}

#[test]
fn system_constraints() {
    use Rule::*;
    assert_violates(SingleServer, System, remove("/devices/server"));
    assert_violates(
        SingleServer,
        System,
        set("/devices/desktop-nixos/role", json!("server")),
    );
    for tunnel in [
        "00000000-0000-0000-0000-000000000000",
        "3f2b8c1e-5d47-1a96-8e0b-7c9d1f6a2b34",
        "3F2B8C1E-5D47-4A96-8E0B-7C9D1F6A2B34",
        "3f2b8c1e5d474a968e0b7c9d1f6a2b34",
        "tunnel",
    ] {
        assert_violates(
            TunnelId,
            System,
            set("/auth/cloudflare_tunnel_id", json!(tunnel)),
        );
    }
    assert_violates(
        InvalidDomain,
        System,
        set(
            "/auth/cloudflare_team_domain",
            json!("https://x.cloudflareaccess.com"),
        ),
    );
    assert_violates(
        OutOfRange,
        System,
        set("/auth/inactive_seat_reclaim_days", json!(6)),
    );
    for key in [
        "/maintenance/vault_zip_max_age_days",
        "/maintenance/ai_idle_index_delay_seconds",
        "/maintenance/nix_gc_older_than_days",
        "/maintenance/presence_history_retention_days",
    ] {
        assert_violates(OutOfRange, System, set(key, json!(0)));
        assert_accepted(System, set(key, json!(1)));
    }
    assert_violates(MissingService, System, remove("/domains/services/ntfy"));

    // Absent and null both mean forever, and are the same state.
    let state = load_with(
        System,
        remove("/maintenance/presence_history_retention_days"),
    )
    .unwrap();
    assert_eq!(
        state.system.maintenance.presence_history_retention_days,
        None
    );
    assert_eq!(state, fixture_state());
    assert_eq!(state.system.oidc_issuer().unwrap(), "https://id.family.com");
}

#[test]
fn domain_rules() {
    use Rule::*;
    const AI: &str = "/domains/services/ai";
    const GIT: &str = "/domains/services/git";
    const MAIL: &str = "/projects/mail-guard/production/domains";

    for bad in [
        "AI.family.com",
        "ai..family.com",
        "-ai.family.com",
        "ai_x.family.com",
        "",
    ] {
        assert_violates(InvalidDomain, System, set(AI, domains(bad, &[])));
    }
    assert_violates(
        RepeatedDomain,
        System,
        set(AI, domains("ai.family.com", &["ai.family.com"])),
    );
    assert_violates(
        RepeatedDomain,
        System,
        set(AI, domains("ai.family.com", &["ai.me.com", "ai.me.com"])),
    );
    assert_violates(
        DomainOutsideZones,
        System,
        set(AI, domains("ai.example.org", &[])),
    );
    // A suffix match alone is not zone membership.
    assert_violates(
        DomainOutsideZones,
        Projects,
        set(MAIL, domains("mail.notfamily.com", &[])),
    );

    assert_violates(
        CloudflareSubdomainDepth,
        Projects,
        set(MAIL, domains("staging.mail-guard.family.com", &[])),
    );
    assert_violates(
        CloudflareSubdomainDepth,
        System,
        set(AI, domains("ai.family.com", &["ai.home.family.com"])),
    );
    // Also while disabled, since enabling must always be possible.
    assert_violates(
        CloudflareSubdomainDepth,
        Projects,
        set(
            "/projects/game-stats/production/domains",
            domains("www.game-stats.family.com", &[]),
        ),
    );
    // Internal-only hosts never use Cloudflare's certificate.
    assert_accepted(System, set(GIT, domains("git.internal.family.com", &[])));
    // The zone apex is above the first level.
    assert_accepted(Projects, set(MAIL, domains("stefanveltmaat.com", &[])));
}

#[test]
fn hostnames_are_globally_unique() {
    use Rule::DuplicateHostname;
    // enabled project vs. core service
    assert_violates(
        DuplicateHostname,
        Projects,
        set(
            "/projects/mail-guard/production/domains",
            domains("ai.me.com", &[]),
        ),
    );
    // enabled project vs. *disabled* project
    assert_violates(
        DuplicateHostname,
        Projects,
        set(
            "/projects/mail-guard/production/domains",
            domains("mail.family.com", &["game-stats.family.com"]),
        ),
    );
    // staging vs. production of the same project
    assert_violates(
        DuplicateHostname,
        Projects,
        set(
            "/projects/mail-guard/staging/domains",
            domains("mail.stefanveltmaat.com", &[]),
        ),
    );
    // two core services
    assert_violates(
        DuplicateHostname,
        System,
        set("/domains/services/vault", domains("ntfy.family.com", &[])),
    );
}

#[test]
fn access_constraints() {
    use Rule::*;
    assert_violates(
        NoActiveAdmin,
        Access,
        set("/users/stefan/enabled", json!(false)),
    );
    assert_violates(
        NoActiveAdmin,
        Access,
        set("/users/stefan/role", json!("user")),
    );
    assert_violates(
        InvalidEmail,
        Access,
        set("/users/mom/email", json!("Mom@family.com")),
    );
    assert_violates(
        DuplicateEmail,
        Access,
        set("/users/mom/email", json!("stefan@family.com")),
    );
    assert_violates(
        FeatureDependency,
        Access,
        set("/users/grandpa/features/ai_personal_index", json!(true)),
    );
    assert_violates(
        FeatureDependency,
        Access,
        set("/users/grandpa/features/ai_shared_index", json!(true)),
    );
    assert_violates(
        UnknownGroup,
        Access,
        set("/users/mom/groups/0", json!("ghosts")),
    );
    // existing group with shared_nas, but not a member
    assert_violates(
        NasAccess,
        Access,
        set("/users/brother/shared_nas_access/media", json!("read_only")),
    );
    // member, but the group has no shared NAS
    assert_violates(
        NasAccess,
        Access,
        set(
            "/users/brother/shared_nas_access/friends",
            json!("read_only"),
        ),
    );
    assert_unparsable(
        Access,
        set("/users/mom/shared_nas_access/media", json!("write")),
    );
    for (project, roles) in [
        ("missing", json!([])),
        ("moms-garden-blog", json!([])),
        ("home-dashboard", json!(["owner"])),
    ] {
        assert_violates(EcosystemRole, Access, |value| {
            value["users"]["brother"]["ecosystem_roles"][project] = roles;
        });
    }
    assert_violates(
        DuplicateInbox,
        Access,
        set("/users/stefan/inboxes/1/id", json!("personal")),
    );
}

#[test]
fn settings_and_apps_constraints() {
    use Rule::*;
    for (key, value) in [
        ("ui_scale", json!(0.7)),
        ("ui_scale", json!(2.05)),
        ("ui_scale", json!(1.12)),
        ("language", json!("dutch")),
        ("keyboard_layout", json!("")),
        ("timezone", json!("Europe/Utrecht")),
    ] {
        for section in ["base", "overrides"] {
            assert_violates(InvalidSetting, Settings, |settings| {
                settings["users"]["mom"][section][key] = value.clone();
            });
        }
        assert_violates(InvalidSetting, Settings, |settings| {
            settings["profiles"]["large-text"]["values"][key] = value.clone();
        });
    }
    for file in [Settings, Apps] {
        assert_violates(
            UnknownProfile,
            file,
            set("/default_profile", json!("missing")),
        );
        assert_violates(
            UnknownProfile,
            file,
            set("/users/mom/profile", json!("missing")),
        );
    }

    assert_violates(PackageOverlap, Apps, set("/users/mom/add", json!(["vlc"])));
    assert_violates(
        PackageOverlap,
        Apps,
        set("/users/mom/remove", json!(["krita"])),
    );
    assert_violates(PackageOverlap, Apps, |apps| {
        apps["users"]["mom"]["add"] = json!(["krita"]);
        apps["users"]["mom"]["remove"] = json!(["krita"]);
    });
    for bad in [
        json!(["vlc", "firefox"]),
        json!(["vlc", "vlc"]),
        json!(["a..b"]),
        json!([".a"]),
        json!(["a b"]),
        json!([""]),
        json!(["$(id)"]),
    ] {
        assert_unparsable(Apps, set("/profiles/family/packages", bad));
    }
}

#[test]
fn project_constraints() {
    use Rule::*;
    assert_violates(
        UnknownUser,
        Projects,
        set("/projects/mail-guard/owner", json!("ghost")),
    );
    assert_violates(
        OwnerWithoutProjects,
        Projects,
        set("/projects/mail-guard/owner", json!("grandpa")),
    );
    assert_violates(
        OwnerWithoutProjects,
        Access,
        set("/users/mom/features/projects", json!(false)),
    );
    assert_violates(UnknownUser, Projects, set(MAIL_SERVICE, json!("ghost")));
    assert_violates(
        MailServiceWithoutEmailSync,
        Projects,
        set(MAIL_SERVICE, json!("grandpa")),
    );
    // In enabled and in disabled environments.
    for env in ["staging", "production"] {
        assert_violates(UnknownGroup, Projects, |value| {
            value["projects"]["home-dashboard"][env]["exposure"]["allowed_groups"] =
                json!(["ghosts"]);
        });
        assert_violates(UnknownUser, Projects, |value| {
            value["projects"]["home-dashboard"][env]["exposure"]["allowed_users"] =
                json!(["ghost"]);
        });
    }
}

#[test]
fn owners_of_projects_cannot_be_disabled() {
    let mut state = fixture_state();
    let original = state.clone();
    match guards::disable_user(&mut state, &id("mom")) {
        Err(StateError::InUse { referenced_by, .. }) => assert_eq!(
            referenced_by,
            ["project:family-recipes", "project:moms-garden-blog"]
        ),
        other => panic!("expected InUse, got {other:?}"),
    }
    assert!(matches!(
        guards::disable_user(&mut state, &id("ghost")),
        Err(StateError::NotFound(_))
    ));
    assert_eq!(state, original);

    for project in state.projects.projects.values_mut() {
        project.owner = id("stefan");
    }
    guards::disable_user(&mut state, &id("mom")).unwrap();
    assert!(!state.access.users[&id("mom")].enabled);
    state.validate().unwrap();
}

#[test]
fn deletion_guards() {
    #[track_caller]
    fn blockers(result: Result<(), StateError>) -> Vec<String> {
        match result {
            Err(StateError::InUse { referenced_by, .. }) => referenced_by,
            other => panic!("expected InUse, got {other:?}"),
        }
    }
    let mut state = fixture_state();
    let original = state.clone();

    assert_eq!(
        blockers(guards::delete_group(&mut state, &id("friends"))),
        ["user:brother", "project:game-stats"]
    );
    assert_eq!(
        blockers(guards::delete_user(&mut state, &id("mom"))),
        ["project:family-recipes", "project:moms-garden-blog"]
    );
    assert_eq!(
        blockers(guards::delete_settings_profile(&mut state, &id("family"))),
        ["settings:default-profile", "user:stefan"]
    );
    assert_eq!(
        blockers(guards::delete_apps_profile(&mut state, &id("developer"))),
        ["user:stefan"]
    );
    assert_eq!(
        blockers(guards::delete_project(&mut state, &id("home-dashboard"))),
        ["user:mom", "user:stefan"]
    );
    assert!(matches!(
        guards::delete_user(&mut state, &id("ghost")),
        Err(StateError::NotFound(_))
    ));
    assert_eq!(state, original, "a refused deletion must change nothing");

    // Even code that skips the guards cannot commit a dangling reference.
    state.access.users.remove("mom");
    assert!(state.validate().unwrap_err().has(Rule::UnknownUser));
    let mut state = original;
    state.access.groups.remove("friends");
    assert!(state.validate().unwrap_err().has(Rule::UnknownGroup));

    // Unreferenced entities can go.
    let mut state = fixture_state();
    guards::delete_user(&mut state, &id("grandpa")).unwrap();
    guards::delete_project(&mut state, &id("mail-guard")).unwrap();
    state.validate().unwrap();
}

#[test]
fn orphans_are_tolerated_found_and_pruned() {
    let mut state = fixture_state();
    state.settings.materialize_user(&id("grandpa")).unwrap();
    state.apps.materialize_user(&id("grandpa")).unwrap();
    assert!(find_orphans(&state).is_empty());
    guards::delete_user(&mut state, &id("grandpa")).unwrap();
    state.validate().unwrap();

    let orphans = find_orphans(&state);
    assert_eq!(orphans.settings, [id("grandpa")].into());
    assert_eq!(orphans.apps, [id("grandpa")].into());
    let targets: Vec<String> = orphans.targets().iter().map(ToString::to_string).collect();
    assert_eq!(targets, ["user:grandpa"]);

    assert_eq!(prune_orphans(&mut state), orphans);
    assert!(find_orphans(&state).is_empty());
    assert_eq!(state.settings, fixture_state().settings);
    assert_eq!(state.apps, fixture_state().apps);
}

#[test]
fn projects_expose_their_configured_environments() {
    let state = fixture_state();
    let envs = state.projects.projects["game-stats"].configured_environments();
    assert_eq!(envs.len(), 1);
    assert_eq!(envs[0].name, EnvironmentName::Production);
    assert!(!envs[0].enabled);
    assert_eq!(
        state.access.users["mom"].shared_nas_access["media"],
        NasAccess::ReadOnly
    );
}
