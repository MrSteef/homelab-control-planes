//! The environment variables of section 4 of `docs/SPEC.md`.

use std::{collections::BTreeSet, fs};

use crate::{
    household::Household,
    processes::{App, Process, Variables, binary, root},
};

const EVERY_APP: [&str; 5] = [
    "APP_HOST",
    "APP_PORT",
    "GIT_AUTO_PUSH",
    "PRESENCE_API_SECRET",
    "STATE_REPO_PATH",
];
const EVERY_WEB_APP: [&str; 8] = [
    "APP_BASE_PATH",
    "APP_DEBUG",
    "APP_ENV",
    "APP_KEY",
    "APP_URL",
    "CF_ACCESS_AUD",
    "OIDC_CLIENT_ID",
    "PRESENCE_API_URL",
];
const CLOUDFLARE: [&str; 3] = [
    "ADAPTER_CLOUDFLARE",
    "CLOUDFLARE_ACCOUNT_ID",
    "CLOUDFLARE_API_TOKEN",
];
/// In the examples as comments.
const OPTIONAL: [&str; 3] = ["CF_ACCESS_ALLOWED_IDPS", "DEV_TEST_JWKS_PATH", "RUST_LOG"];

fn variables_of(app: App) -> BTreeSet<&'static str> {
    let own: &[&str] = match app {
        App::Presence => &["PRESENCE_DATABASE_PATH"],
        App::Settings => &["ADAPTER_HEALTH", "ADAPTER_SECRETS"],
        App::Store => &["ADAPTER_CATALOG", "ADAPTER_DEPLOY"],
        App::Projects => &["ADAPTER_PROJECTS"],
    };
    let mut names: BTreeSet<_> = EVERY_APP.iter().chain(own).copied().collect();
    if app != App::Presence {
        names.extend(EVERY_WEB_APP);
    }
    if matches!(app, App::Settings | App::Projects) {
        names.extend(CLOUDFLARE);
    }
    names
}

/// Everything that a binary refuses to start without. The rest has a default,
/// or is only needed with `ADAPTER_CLOUDFLARE=live`.
fn required(app: App) -> impl Iterator<Item = &'static str> {
    let optional = [
        "APP_BASE_PATH",
        "APP_DEBUG",
        "APP_ENV",
        "APP_URL",
        "CLOUDFLARE_ACCOUNT_ID",
        "CLOUDFLARE_API_TOKEN",
        "GIT_AUTO_PUSH",
    ];
    let names = variables_of(app).into_iter();
    names.filter(move |name| !optional.contains(name))
}

#[test]
fn the_examples_and_the_documentation_are_complete() {
    // This one is shared by two apps.
    let mut expected = variables_of(App::Presence);
    expected.extend(variables_of(App::Settings));
    let names = |app: App| BTreeSet::from_iter(app.example_variables().into_keys());
    assert!(names(App::Settings).iter().eq(expected.iter()));
    for app in [App::Store, App::Projects] {
        assert!(names(app).iter().eq(variables_of(app).iter()), "{app:?}");
    }

    let documented = App::ALL.into_iter().flat_map(variables_of);
    let documented: BTreeSet<_> = documented.chain(OPTIONAL).collect();
    for document in ["README.md", "docs/SPEC.md"] {
        let text = fs::read_to_string(root().join(document)).unwrap();
        for name in &documented {
            assert!(
                text.contains(&format!("`{name}")),
                "{name} is not in {document}"
            );
        }
    }
}

/// How `app` refuses to start with these variables.
async fn refusal(household: &Household, app: App, variables: &Variables) -> String {
    let mut process = Process::spawn(app, binary(app), variables, household.directory());
    match process.ready().await {
        Ok(()) => panic!("{} starts anyway:\n{}", app.name(), process.log()),
        Err(log) => log,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_variable_stops_the_start_and_is_named() {
    let household = Household::new().await;
    for app in App::ALL {
        for name in required(app) {
            let mut variables = household.variables(app);
            variables.insert(name.into(), String::new());
            let log = refusal(&household, app, &variables).await;
            assert!(log.contains(name), "{} without {name}:\n{log}", app.name());
        }
    }
}

/// Never a silent fallback to a mock.
#[tokio::test(flavor = "multi_thread")]
async fn adapters_for_nixos_are_refused_until_they_exist() {
    let household = Household::new().await;
    for (app, name, value) in [
        (App::Settings, "ADAPTER_HEALTH", "nixos"),
        (App::Settings, "ADAPTER_SECRETS", "sops"),
        (App::Store, "ADAPTER_CATALOG", "nixpkgs"),
        (App::Store, "ADAPTER_DEPLOY", "nixos"),
        (App::Projects, "ADAPTER_PROJECTS", "nixos"),
    ] {
        let mut variables = household.variables(app);
        variables.insert(name.into(), value.into());
        let log = refusal(&household, app, &variables).await;
        let expected = format!("{name}={value} is not available in this version yet");
        assert!(log.contains(&expected), "{log}");
    }
    for app in [App::Settings, App::Projects] {
        let mut variables = household.variables(app);
        variables.insert("ADAPTER_CLOUDFLARE".into(), "live".into());
        let log = refusal(&household, app, &variables).await;
        assert!(log.contains("CLOUDFLARE_"), "{log}");
    }
}
