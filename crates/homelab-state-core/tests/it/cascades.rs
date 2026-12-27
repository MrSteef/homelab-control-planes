use homelab_state_core::{
    StateError,
    cascade::{CascadeMode, CascadeOutcome, DeviationStatus, PackageChange},
    model::{
        AppsUser, Browser, PackageName, PackageSet, SettingKey, SettingValue, SettingsOverrides,
        Theme,
    },
};

use crate::support::{fixture_state, id};
use DeviationStatus::*;

fn targets(outcome: &CascadeOutcome) -> Vec<String> {
    outcome.targets.iter().map(ToString::to_string).collect()
}

fn packages(names: &[&str]) -> PackageSet {
    names
        .iter()
        .map(|name| PackageName::new(*name).unwrap())
        .collect()
}

fn package(name: &str) -> PackageName {
    PackageName::new(name).unwrap()
}

// In the fixtures, stefan is on the default settings profile `family` with
// overrides, mom is on `large-text`, and brother has no entry. Grandpa has none
// either, but is disabled.

#[test]
fn settings_resolution() {
    let settings = fixture_state().settings;
    let stefan = settings.resolve_user(&id("stefan")).unwrap().effective();
    assert_eq!((stefan.ui_scale, stefan.language.as_str()), (1.1, "en_US"));
    assert_eq!(stefan.browser, Browser::Firefox);

    let brother = settings.resolve_user(&id("brother")).unwrap();
    assert_eq!(brother.profile, id("family"));
    assert_eq!(brother.effective(), settings.profiles["family"].values);
}

#[test]
fn settings_deviation_classification() {
    let settings = fixture_state().settings;
    let deviations = settings.deviations(&id("mom")).unwrap();
    let of = |key| deviations.iter().find(|d| d.key == key).unwrap();
    assert_eq!(of(SettingKey::Theme).status, DeviationStatus::UserOverride);
    assert_eq!(
        of(SettingKey::Theme).effective_value,
        SettingValue::Theme(Theme::System)
    );
    // base 1.25, but the profile has since moved to 1.5
    let scale = of(SettingKey::UiScale);
    assert_eq!(scale.status, DeviationStatus::OutdatedDefault);
    assert_eq!(scale.effective_value, SettingValue::UiScale(1.25));
    assert_eq!(scale.profile_value, SettingValue::UiScale(1.5));
    assert_eq!(of(SettingKey::Browser).status, DeviationStatus::InSync);

    assert!(
        settings
            .deviations(&id("brother"))
            .unwrap()
            .iter()
            .all(|d| d.status == DeviationStatus::InSync)
    );
}

#[test]
fn settings_profile_only_pins_implicit_users_to_the_old_value() {
    let mut state = fixture_state();
    let before = state.settings.clone();
    let outcome = state
        .settings
        .cascade(
            &state.access,
            &id("family"),
            SettingValue::Browser(Browser::Brave),
            CascadeMode::ProfileOnly,
        )
        .unwrap();

    assert_eq!(targets(&outcome), ["settings-profile:family"]);
    let settings = &state.settings;
    assert_eq!(settings.profiles["family"].values.browser, Browser::Brave);
    let brother = &settings.users["brother"];
    assert_eq!(brother.profile, id("family"));
    assert_eq!(brother.base, before.profiles["family"].values);
    assert_eq!(brother.overrides, SettingsOverrides::default());
    // Existing entries are untouched; disabled users are not materialized.
    assert_eq!(settings.users["stefan"], before.users["stefan"]);
    assert_eq!(settings.users["mom"], before.users["mom"]);
    assert!(!settings.users.contains_key("grandpa"));
    state.validate().unwrap();
}

#[test]
fn settings_profile_only_on_another_profile_materializes_nobody() {
    let mut state = fixture_state();
    state
        .settings
        .cascade(
            &state.access,
            &id("large-text"),
            SettingValue::UiScale(1.75),
            CascadeMode::ProfileOnly,
        )
        .unwrap();
    assert_eq!(state.settings.users, fixture_state().settings.users);
    assert_eq!(state.settings.profiles["large-text"].values.ui_scale, 1.75);
}

#[test]
fn settings_sync_base_preserves_overrides() {
    let mut state = fixture_state();
    let before = state.settings.clone();
    let outcome = state
        .settings
        .cascade(
            &state.access,
            &id("family"),
            SettingValue::UiScale(1.25),
            CascadeMode::SyncBase,
        )
        .unwrap();

    assert_eq!(
        targets(&outcome),
        ["user:brother", "user:stefan", "settings-profile:family"]
    );
    let stefan = &state.settings.users["stefan"];
    assert_eq!(stefan.base.ui_scale, 1.25);
    assert_eq!(stefan.overrides, before.users["stefan"].overrides);
    assert_eq!(stefan.effective().ui_scale, 1.1);
    // On another profile: untouched. Implicit: follows without an entry.
    assert_eq!(state.settings.users["mom"], before.users["mom"]);
    assert!(!state.settings.users.contains_key("brother"));
    let brother = state.settings.resolve_user(&id("brother")).unwrap();
    assert_eq!(brother.effective().ui_scale, 1.25);
}

#[test]
fn settings_force_sync_clears_only_that_override() {
    let mut state = fixture_state();
    state
        .settings
        .cascade(
            &state.access,
            &id("family"),
            SettingValue::UiScale(1.25),
            CascadeMode::ForceSync,
        )
        .unwrap();
    let stefan = &state.settings.users["stefan"];
    assert_eq!(stefan.effective().ui_scale, 1.25);
    assert_eq!(stefan.overrides.ui_scale, None);
    assert_eq!(stefan.overrides.language.as_deref(), Some("en_US"));
    let mom = &state.settings.users["mom"];
    assert_eq!(*mom, fixture_state().settings.users["mom"]);
}

#[test]
fn cascading_an_unknown_profile_fails() {
    let mut state = fixture_state();
    let result = state.settings.cascade(
        &state.access,
        &id("missing"),
        SettingValue::UiScale(1.0),
        CascadeMode::SyncBase,
    );
    assert!(matches!(result, Err(StateError::NotFound(_))));
}

// For apps, stefan is on `developer` (base without the newer `vscode`, vlc
// removed, kdenlive added), mom is on the default `family` with gimp added,
// and brother is implicit.

#[test]
fn apps_resolution_and_deviation() {
    let apps = fixture_state().apps;
    let stefan = apps.resolve_user(&id("stefan")).unwrap();
    assert_eq!(
        stefan.effective(),
        packages(&["alacritty", "firefox", "git", "kdePackages.kdenlive"])
    );
    let brother = apps.resolve_user(&id("brother")).unwrap();
    assert_eq!(brother.effective(), apps.profiles["family"].packages);

    let summary: Vec<_> = apps
        .deviations(&id("stefan"))
        .unwrap()
        .into_iter()
        .map(|d| (d.package.to_string(), d.status, d.in_profile, d.installed))
        .collect();
    assert_eq!(
        summary,
        [
            ("alacritty".into(), InSync, true, true),
            ("firefox".into(), InSync, true, true),
            ("git".into(), InSync, true, true),
            ("kdePackages.kdenlive".into(), UserOverride, false, true),
            ("vlc".into(), UserOverride, true, false),
            ("vscode".into(), OutdatedDefault, true, false),
        ]
    );
}

#[test]
fn apps_profile_only_pins_implicit_users_to_the_old_set() {
    let mut state = fixture_state();
    let before = state.apps.clone();
    let outcome = state
        .apps
        .cascade(
            &state.access,
            &id("family"),
            &PackageChange::Add(package("krita")),
            CascadeMode::ProfileOnly,
        )
        .unwrap();
    assert_eq!(targets(&outcome), ["apps-profile:family"]);
    let brother = &state.apps.users["brother"];
    assert_eq!(brother.base_packages, before.profiles["family"].packages);
    assert!(brother.add.is_empty() && brother.remove.is_empty());
    assert_eq!(state.apps.users["mom"], before.users["mom"]);
    assert!(!state.apps.users.contains_key("grandpa"));
    assert!(state.apps.profiles["family"].packages.contains("krita"));
    state.validate().unwrap();
}

#[test]
fn apps_sync_base_normalizes_add_and_remove() {
    // Adding what mom already added moves it from `add` into her base.
    let mut state = fixture_state();
    let outcome = state
        .apps
        .cascade(
            &state.access,
            &id("family"),
            &PackageChange::Add(package("gimp")),
            CascadeMode::SyncBase,
        )
        .unwrap();
    assert_eq!(
        targets(&outcome),
        ["user:brother", "user:mom", "apps-profile:family"]
    );
    let mom = &state.apps.users["mom"];
    assert!(mom.base_packages.contains("gimp") && mom.add.is_empty());
    state.validate().unwrap();

    // Removing what stefan already removed drops it from his `remove`.
    state
        .apps
        .cascade(
            &state.access,
            &id("developer"),
            &PackageChange::Remove(package("vlc")),
            CascadeMode::SyncBase,
        )
        .unwrap();
    let stefan = &state.apps.users["stefan"];
    assert!(!stefan.base_packages.contains("vlc") && stefan.remove.is_empty());
    assert_eq!(stefan.add, packages(&["kdePackages.kdenlive"]));
    // Only the edited package is synced: vscode stays an outdated default.
    assert!(!stefan.base_packages.contains("vscode"));
    state.validate().unwrap();
}

#[test]
fn apps_sync_base_keeps_a_removal_but_force_sync_does_not() {
    let add = PackageChange::Add(package("vlc"));
    let mut state = fixture_state();
    state
        .apps
        .cascade(&state.access, &id("developer"), &add, CascadeMode::SyncBase)
        .unwrap();
    assert!(!state.apps.users["stefan"].effective().contains("vlc"));

    state
        .apps
        .cascade(
            &state.access,
            &id("developer"),
            &add,
            CascadeMode::ForceSync,
        )
        .unwrap();
    assert!(state.apps.users["stefan"].effective().contains("vlc"));
    state.validate().unwrap();
}

#[test]
fn apps_force_sync_removal_also_drops_a_personal_add() {
    let remove = PackageChange::Remove(package("gimp"));
    for (mode, kept) in [
        (CascadeMode::SyncBase, true),
        (CascadeMode::ForceSync, false),
    ] {
        let mut state = fixture_state();
        state
            .apps
            .cascade(&state.access, &id("family"), &remove, mode)
            .unwrap();
        let mom = state.apps.users["mom"].effective();
        assert_eq!(mom.contains("gimp"), kept, "{mode:?}");
        state.validate().unwrap();
    }
}

#[test]
fn package_choices_never_overlap() {
    let mut state = fixture_state();
    let mut mom = state.apps.users["mom"].clone();
    let mut check = |user: &AppsUser, add: &[&str], remove: &[&str]| {
        assert_eq!(
            (&user.add, &user.remove),
            (&packages(add), &packages(remove))
        );
        state.apps.users.insert(id("mom"), user.clone());
        state.validate().unwrap();
    };
    let (vlc, krita) = (package("vlc"), package("krita"));

    // Twice, because a second click must not change anything.
    for _ in 0..2 {
        mom.install(&krita);
        mom.uninstall(&vlc);
        check(&mom, &["gimp", "krita"], &["vlc"]);
    }

    // Choices that the new base already covers are dropped.
    let mut rebased = mom.clone();
    rebased.rebase(packages(&["krita", "vlc"]));
    check(&rebased, &["gimp"], &["vlc"]);
    rebased.rebase(packages(&["firefox"]));
    check(&rebased, &["gimp"], &[]);

    mom.install(&vlc);
    mom.uninstall(&krita);
    check(&mom, &["gimp"], &[]);

    mom.uninstall(&vlc);
    mom.reset(&vlc);
    mom.reset(&package("gimp"));
    check(&mom, &[], &[]);
}
