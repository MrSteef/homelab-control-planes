//! Sign-in as it is deployed.

use std::{collections::BTreeSet, fs, process::Command};

use reqwest::StatusCode;
use serde_json::{Value, json};

use crate::{
    household::*,
    processes::{App, Process, Profile, build, root},
};

async fn status(household: &Household, app: App, headers: &[(&str, String)]) -> StatusCode {
    let request = household
        .client()
        .get(household.url(app))
        .header("host", app.host());
    let request = headers.iter().fold(request, |request, (name, value)| {
        request.header(*name, value)
    });
    let request = request.header("x-inertia", "true");
    request.send().await.unwrap().status()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_app_only_accepts_its_own_tokens() {
    let household = Household::with(&App::WEB).await;
    let cloudflare = "cf-access-jwt-assertion";
    let proxy = "x-auth-request-access-token";
    for app in App::WEB {
        for headers in [
            vec![(cloudflare, cloudflare_token(app, STEFAN))],
            vec![(proxy, pocket_id_token(app, STEFAN))],
            vec![(
                "authorization",
                format!("Bearer {}", pocket_id_token(app, STEFAN)),
            )],
        ] {
            assert_eq!(status(&household, app, &headers).await, 200);
        }
        assert_eq!(status(&household, app, &[]).await, 401);
        for other in App::WEB.into_iter().filter(|other| *other != app) {
            for headers in [
                [(cloudflare, cloudflare_token(other, STEFAN))],
                [(proxy, pocket_id_token(other, STEFAN))],
            ] {
                assert_eq!(status(&household, app, &headers).await, 401);
            }
        }
        // One issuer cannot speak for the other.
        let swapped = [(cloudflare, pocket_id_token(app, STEFAN))];
        assert_eq!(status(&household, app, &swapped).await, 401);
        for nobody in ["stranger@family.com", "grandpa@family.com"] {
            let token = [(cloudflare, cloudflare_token(app, nobody))];
            assert_eq!(status(&household, app, &token).await, 403, "{nobody}");
        }
    }
}

/// The test issuer sits behind a feature, which only `[dev-dependencies]` may
/// turn on.
#[test]
fn the_test_issuer_is_not_part_of_any_binary() {
    let mut cargo = Command::new(env!("CARGO"));
    cargo
        .current_dir(root())
        .args(["tree", "--locked", "--edges", "normal,features"]);
    for app in App::ALL {
        cargo.args(["--package", app.name()]);
    }
    let output = cargo.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let tree = String::from_utf8(output.stdout).unwrap();
    assert!(tree.contains("homelab-auth"), "{tree}");
    assert!(!tree.contains("test-support"), "{tree}");
}

/// Cargo sometimes links the wrong one into a binary if two libraries of the
/// workspace have the same name: `projects` then serves the app store.
#[test]
fn no_two_libraries_have_the_same_name() {
    let mut cargo = Command::new(env!("CARGO"));
    cargo
        .current_dir(root())
        .args(["metadata", "--locked", "--no-deps", "--format-version=1"]);
    let output = cargo.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut names = BTreeSet::new();
    for package in metadata["packages"].as_array().unwrap() {
        for target in package["targets"].as_array().unwrap() {
            if target["kind"] == json!(["lib"]) {
                let name = target["name"].as_str().unwrap();
                assert!(names.insert(name), "{name} is used twice");
            }
        }
    }
    assert!(names.contains("settings"), "{names:?}");
}

/// Takes minutes, because it builds everything with optimizations:
/// `cargo test -p homelab-e2e -- --ignored`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "builds all binaries in release mode"]
async fn release_binaries_do_not_know_the_development_keys() {
    let binaries = build(Profile::Release);
    for (name, path) in &binaries {
        let bytes = fs::read(path).unwrap();
        let contains = |text: &str| {
            bytes
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        };
        assert!(
            contains("STATE_REPO_PATH"),
            "{name}: cannot search the binary"
        );
        assert!(!contains("DEV_TEST_JWKS_PATH"), "{name}");
    }

    let household = Household::new().await;
    for app in App::WEB {
        // A debug build would accept this token.
        let variables = household.variables(app);
        assert!(variables.contains_key("DEV_TEST_JWKS_PATH"));
        let binary = &binaries[app.name()];
        let mut process = Process::spawn(app, binary, &variables, household.directory());
        process.ready().await.unwrap();
        let token = [("cf-access-jwt-assertion", cloudflare_token(app, STEFAN))];
        let status = status(&household, app, &token).await;
        assert!(
            status.is_client_error() || status.is_server_error(),
            "{status}"
        );
        assert!(!process.log().contains("development"), "{}", process.log());
    }
}
