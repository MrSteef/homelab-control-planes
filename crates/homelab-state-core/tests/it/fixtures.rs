use std::{collections::BTreeSet, fs};

use homelab_state_core::{StateFile, state::parse_file};
use serde_json::Value;

use crate::support::{fixture_dir, fixture_state};
use homelab_state_core::model::*;

#[test]
fn fixtures_are_valid_and_round_trip_byte_for_byte() {
    let state = fixture_state();
    state.validate().unwrap();
    for file in StateFile::ALL {
        let on_disk = fs::read_to_string(fixture_dir().join(file.path())).unwrap();
        assert_eq!(state.to_json(file).unwrap(), on_disk, "{file}");
    }
}

/// The fixtures are the contract for `homelab-core`, so they must show every
/// variant that NixOS has to handle.
#[test]
fn fixtures_cover_every_enum_variant() {
    fn collect(value: &Value, tags: &mut BTreeSet<String>) {
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    if let (true, Some(tag)) = (
                        ["role", "type", "kind", "mode", "state", "visibility"]
                            .contains(&key.as_str()),
                        value.as_str(),
                    ) {
                        tags.insert(format!("{key}={tag}"));
                    }
                    collect(value, tags);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| collect(item, tags)),
            _ => {}
        }
    }
    let mut tags = BTreeSet::new();
    let mut environments = BTreeSet::new();
    for file in StateFile::ALL {
        let json = fs::read_to_string(fixture_dir().join(file.path())).unwrap();
        let value: Value = serde_json::from_str(&json).unwrap();
        collect(&value, &mut tags);
        if file == StateFile::Projects {
            for project in value["projects"].as_object().unwrap().values() {
                for env in ["staging", "production"] {
                    environments.insert(format!("{} {}", project["kind"], project[env]["state"]));
                }
            }
        }
    }
    for tag in [
        "role=server",
        "role=workstation",
        "role=chromebook",
        "role=admin",
        "role=user",
        "type=proton_bridge",
        "type=gmail",
        "type=outlook",
        "type=imap",
        "type=internal_only",
        "type=cloudflare_protected",
        "type=cloudflare_public",
        "kind=git_app",
        "kind=wordpress",
        "mode=forgejo_primary",
        "mode=github_primary",
        "state=initial",
        "state=disabled",
        "state=enabled",
        "visibility=public",
        "visibility=private",
    ] {
        assert!(tags.contains(tag), "no fixture uses {tag}");
    }
    assert_eq!(environments.len(), 6, "{environments:?}");
}

/// The example documents in SCHEMAS.md must parse as they are printed there.
#[test]
fn documented_examples_parse() {
    let docs = fs::read_to_string(fixture_dir().join("../../docs/SCHEMAS.md")).unwrap();
    let examples: Vec<&str> = docs
        .split("```json\n")
        .skip(1)
        .map(|rest| rest.split("```").next().unwrap())
        .filter(|json| json.contains("schema_version"))
        .collect();
    let [system, access, settings, apps, projects] = examples[..] else {
        panic!("expected five examples, found {}", examples.len());
    };
    // The system example is complete, so it must also be valid as printed.
    let mut state = fixture_state();
    state.system = parse_file::<SystemFile>(StateFile::System, system).unwrap();
    state.validate().unwrap();
    parse_file::<AccessFile>(StateFile::Access, access).unwrap();
    parse_file::<SettingsFile>(StateFile::Settings, settings).unwrap();
    parse_file::<AppsFile>(StateFile::Apps, apps).unwrap();
    parse_file::<ProjectsFile>(StateFile::Projects, projects).unwrap();
}
