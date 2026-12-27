//! The dry-run planner against the golden fixtures.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a panic is how a test fails; clippy.toml only covers #[test] functions, not their helpers"
)]

use std::{collections::BTreeSet, path::Path};

use SeatRevocationReason::*;
use homelab_adapters::cloudflare::*;
use homelab_state_core::{HomelabState, StateSnapshot};

fn snapshot(edit: impl FnOnce(&mut HomelabState)) -> StateSnapshot {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/valid");
    let mut state = HomelabState::load(&root).unwrap();
    edit(&mut state);
    state.validate().unwrap();
    StateSnapshot::new(state).unwrap()
}

fn target(hostname: &str, path: Option<&str>) -> AccessTarget {
    AccessTarget {
        hostname: hostname.into(),
        path: path.map(str::to_owned),
    }
}

/// An account that already matches `desired`.
fn in_sync(desired: &DesiredState) -> RemoteState {
    RemoteState {
        access_groups: desired
            .access_groups
            .iter()
            .map(|(name, members)| RemoteAccessGroup {
                id: format!("id of {name}"),
                name: name.clone(),
                members: members.iter().cloned().map(AccessRule::Email).collect(),
                has_other_rules: false,
            })
            .collect(),
        access_apps: desired
            .access_apps
            .iter()
            .map(|(name, app)| RemoteAccessApp {
                id: format!("id of {name}"),
                name: name.clone(),
                destinations: app.destinations.iter().cloned().collect(),
                rules: app.rules.clone(),
                has_other_policies: false,
                allowed_idps: BTreeSet::new(),
            })
            .collect(),
        dns_records: desired
            .hostnames
            .iter()
            .map(|(host, zone)| record(host, zone, "CNAME", &desired.tunnel_target))
            .collect(),
        ..RemoteState::default()
    }
}

fn record(host: &str, zone: &str, record_type: &str, content: &str) -> DnsRecord {
    DnsRecord {
        id: format!("id of {host} {record_type}"),
        hostname: host.into(),
        zone: zone.into(),
        record_type: record_type.into(),
        content: content.into(),
        proxied: true,
    }
}

fn summary(plan: &CloudflarePlan) -> Vec<String> {
    plan.changes.iter().map(ToString::to_string).collect()
}

#[test]
fn desired_state_follows_the_exposure_rules() {
    let desired = DesiredState::from_snapshot(&snapshot(|_| {}));
    let hosts: Vec<_> = desired.hostnames.keys().map(String::as_str).collect();
    assert_eq!(
        hosts,
        [
            "ai.family.com",
            "ai.me.com",
            "app-store.family.com",
            "code.family.com",
            "dashboard.family.com",
            "dashboard.me.com",
            "desktop.family.com",
            "garden-staging.family.com",
            "garden.family.com",
            "id.family.com",
            "mail.stefanveltmaat.com",
            "nas.family.com",
            "photos.family.com",
            "projects.family.com",
            "settings.family.com",
            "settings.me.com",
        ],
        "no internal services, internal_only or disabled environments"
    );
    assert_eq!(desired.hostnames["ai.me.com"], "me.com");
    assert_eq!(
        desired.tunnel_target,
        "3f2b8c1e-5d47-4a96-8e0b-7c9d1f6a2b34.cfargotunnel.com"
    );

    // Who can open a destination, with the Access groups written out.
    let allowed = |host: &str, path: Option<&str>| -> Option<Vec<&str>> {
        let target = target(host, path);
        let app = desired
            .access_apps
            .values()
            .find(|app| app.destinations.contains(&target))?;
        let mut emails = BTreeSet::new();
        for rule in &app.rules {
            match rule {
                AccessRule::Email(email) => _ = emails.insert(email.as_str()),
                AccessRule::Group(name) => {
                    emails.extend(desired.access_groups[name].iter().map(String::as_str));
                }
                AccessRule::Other(rule) => panic!("{rule}"),
            }
        }
        Some(emails.into_iter().collect())
    };
    let (brother, mom, stefan) = ("brother@family.com", "mom@family.com", "stefan@family.com");
    assert_eq!(
        allowed("settings.me.com", None),
        Some(vec![brother, mom, stefan])
    );
    // By feature, not by role: brother is no admin.
    assert_eq!(
        allowed("code.family.com", None),
        Some(vec![brother, stefan])
    );
    assert_eq!(allowed("mail.stefanveltmaat.com", None), Some(vec![stefan]));
    // By group. Grandpa is in it too, but disabled.
    assert_eq!(
        allowed("garden-staging.family.com", None),
        Some(vec![brother, mom, stefan])
    );
    // The login page itself must stay reachable.
    assert_eq!(allowed("id.family.com", None), None);
    // A public blog has no app for the site, but does for its admin pages.
    assert_eq!(allowed("garden.family.com", None), None);
    for host in ["garden.family.com", "garden-staging.family.com"] {
        for path in ["/wp-admin*", "/wp-login.php"] {
            assert_eq!(allowed(host, Some(path)), Some(vec![mom, stefan]));
        }
    }
    // Every hostname of a service shares one app, and so one audience tag.
    assert_eq!(
        desired.access_apps["homelab: settings"].destinations,
        [
            target("settings.family.com", None),
            target("settings.me.com", None)
        ]
    );
}

#[test]
fn an_app_that_nobody_may_use_is_still_protected() {
    let desired = DesiredState::from_snapshot(&snapshot(|state| {
        for user in state.access.users.values_mut() {
            user.features.code = false;
        }
    }));
    assert!(desired.access_apps["homelab: code"].rules.is_empty());
    assert!(!desired.access_groups.contains_key("homelab: feature code"));
}

#[tokio::test]
async fn sync_is_idempotent() {
    let snapshot = snapshot(|_| {});
    let desired = DesiredState::from_snapshot(&snapshot);
    let adapter = DryRunCloudflareAdapter::default();
    let first = adapter.sync_from_state(&snapshot).await.unwrap();
    assert_eq!(
        first.changes.len(),
        desired.access_groups.len() + desired.access_apps.len() + desired.hostnames.len()
    );
    assert!(summary(&first).iter().all(|c| c.starts_with("Create")));

    adapter.set_remote(in_sync(&desired));
    let second = adapter.sync_from_state(&snapshot).await.unwrap();
    assert_eq!(second, CloudflarePlan::default());
}

#[tokio::test]
async fn state_changes_become_minimal_diffs() {
    let before = DesiredState::from_snapshot(&snapshot(|_| {}));
    let mut remote = in_sync(&before);
    let photos = |r: &&mut DnsRecord| r.hostname == "photos.family.com";
    remote.dns_records.iter_mut().find(photos).unwrap().proxied = false;
    let adapter = DryRunCloudflareAdapter::with_remote(remote);

    let after = snapshot(|state| {
        state.projects.projects.remove("mail-guard");
        state.access.users.get_mut("mom").unwrap().features.nas = false;
    });
    let plan = adapter.plan_sync(&after).await.unwrap();
    assert_eq!(
        summary(&plan),
        [
            "Update Access group homelab: feature nas",
            "Update tunnel CNAME photos.family.com",
            // The hostname goes before its protection does.
            "Delete tunnel CNAME mail.stefanveltmaat.com",
            "Delete Access app homelab: mail-guard production",
        ]
    );
    assert_eq!(plan.changes[0].removed, ["mom@family.com"]);
}

#[test]
fn foreign_resources_are_never_touched() {
    let snapshot = snapshot(|_| {});
    let desired = DesiredState::from_snapshot(&snapshot);
    let mut remote = in_sync(&desired);
    // Unrelated records, including ones that share a wanted hostname.
    let zone = "family.com";
    remote.dns_records.extend([
        record(zone, zone, "MX", "mail.protonmail.ch"),
        record(zone, zone, "TXT", "v=spf1 include:_spf.protonmail.ch ~all"),
        record(
            "protonmail._domainkey.family.com",
            zone,
            "CNAME",
            "protonmail.domainkey.example",
        ),
        record(
            "old.family.com",
            zone,
            "CNAME",
            "another-tunnel.cfargotunnel.com",
        ),
        record("txt-only.family.com", zone, "TXT", &desired.tunnel_target),
        record("ai.family.com", zone, "TXT", "verification=1"),
    ]);
    remote.access_apps.push(RemoteAccessApp {
        id: "handmade".into(),
        name: "Handmade".into(),
        destinations: [target("elsewhere.example.com", None)].into(),
        rules: BTreeSet::new(),
        has_other_policies: true,
        allowed_idps: BTreeSet::new(),
    });
    assert_eq!(plan(&desired, &remote), CloudflarePlan::default());

    // A wanted name that is taken is reported, not overwritten.
    for taken in [
        record("ai.family.com", zone, "A", "203.0.113.9"),
        record(
            "ai.family.com",
            zone,
            "CNAME",
            "another-tunnel.cfargotunnel.com",
        ),
    ] {
        let mut remote = in_sync(&desired);
        remote.dns_records.retain(|r| r.hostname != "ai.family.com");
        remote.dns_records.push(taken);
        for app in &mut remote.access_apps {
            if app.name == "homelab: nas" {
                app.name = "Handmade NAS".into();
            }
        }
        let plan = plan(&desired, &remote);
        assert!(plan.changes.is_empty(), "{:?}", summary(&plan));
        let blocked: Vec<_> = plan.blocked.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(blocked, ["nas.family.com", "ai.family.com"]);
    }
}

#[test]
fn seats_of_disabled_unknown_and_inactive_users_are_reclaimed() {
    const DAY: i64 = 86_400;
    let now = 1_000 * DAY;
    let seat = |email: &str, idle_days: Option<i64>| AccessSeat {
        seat_uid: format!("seat of {email}"),
        email: email.into(),
        last_seen_at: idle_days.map(|days| now - days * DAY),
        uses_gateway: false,
    };
    let revocations = plan_seat_reclamation(
        &snapshot(|_| {}),
        &[
            seat("Stefan@family.com", Some(59)),
            seat("mom@family.com", Some(60)),
            seat("brother@family.com", None),
            seat("grandpa@family.com", Some(1)),
            seat("stranger@example.com", Some(1)),
        ],
        now,
    );
    let result: Vec<_> = revocations
        .iter()
        .map(|r| (r.email.as_str(), r.reason))
        .collect();
    assert_eq!(
        result,
        [
            ("mom@family.com", Inactive),
            ("grandpa@family.com", NoEnabledUser),
            ("stranger@example.com", NoEnabledUser),
        ]
    );
}
