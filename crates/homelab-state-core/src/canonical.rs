//! Deterministic JSON, strict parsing and atomic file replacement.

use std::{
    fs::{self, File, Permissions},
    io::{self, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
};

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// Serializes with 2-space indentation, sorted object keys and one trailing
/// newline.
///
/// # Errors
///
/// If `value` cannot be represented as JSON.
pub fn to_canonical_json<T: Serialize>(value: &T) -> serde_json::Result<String> {
    let value = sort_keys(serde_json::to_value(value)?);
    let mut json = serde_json::to_string_pretty(&value)?;
    json.push('\n');
    Ok(json)
}

/// `serde_json::Map` is sorted by default, but any dependency can switch it to
/// insertion order through the `preserve_order` feature. Rebuilding every map
/// in sorted order gives the same bytes either way.
fn sort_keys(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<_> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, sort_keys(value)))
                    .collect::<Map<_, _>>(),
            )
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sort_keys).collect()),
        scalar => scalar,
    }
}

/// Lowercase hex SHA-256 of a value's canonical JSON.
///
/// # Errors
///
/// If `value` cannot be represented as JSON.
pub fn canonical_sha256<T: Serialize>(value: &T) -> serde_json::Result<String> {
    Ok(hex::encode(Sha256::digest(to_canonical_json(value)?)))
}

/// Parses JSON and rejects any field the type does not know.
///
/// `#[serde(deny_unknown_fields)]` can't do this alone: it is incompatible with
/// the flattened `role`/`kind` enums, and serde ignores extra fields next to
/// unit variants such as `{"state": "initial", "branch": "main"}`. Instead,
/// every field that would be lost by a round trip is reported.
///
/// # Errors
///
/// A message naming the syntax error, type mismatch or unknown fields.
pub fn parse_strict<T: Serialize + DeserializeOwned>(json: &str) -> Result<T, String> {
    let typed: T = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let input: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let output = serde_json::to_value(&typed).map_err(|e| e.to_string())?;
    let mut lost = Vec::new();
    find_lost_fields(&input, &output, "", &mut lost);
    if lost.is_empty() {
        Ok(typed)
    } else {
        Err(format!("fields not allowed here: {}", lost.join(", ")))
    }
}

fn find_lost_fields(input: &Value, output: &Value, path: &str, lost: &mut Vec<String>) {
    match (input, output) {
        (Value::Object(input), Value::Object(output)) => {
            for (key, value) in input {
                let path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                match output.get(key) {
                    Some(kept) => find_lost_fields(value, kept, &path, lost),
                    None => lost.push(path),
                }
            }
        }
        (Value::Array(input), Value::Array(output)) => {
            for (index, (value, kept)) in input.iter().zip(output).enumerate() {
                find_lost_fields(value, kept, &format!("{path}[{index}]"), lost);
            }
        }
        _ => {}
    }
}

/// Replaces `path` atomically: temp file in the same directory, `fsync`,
/// `rename`, then `fsync` of the directory. An existing file keeps its mode; a
/// new one gets `new_file_mode`.
///
/// # Errors
///
/// If any step fails. `path` then still has its previous contents.
pub fn write_atomic(path: &Path, contents: &[u8], new_file_mode: u32) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mode = match fs::metadata(path) {
        Ok(existing) => existing.permissions().mode() & 0o7777,
        Err(e) if e.kind() == io::ErrorKind::NotFound => new_file_mode,
        Err(e) => return Err(e),
    };
    let mut temp = tempfile::Builder::new().prefix(".tmp-").tempfile_in(dir)?;
    temp.write_all(contents)?;
    temp.as_file()
        .set_permissions(Permissions::from_mode(mode))?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|e| e.error)?;
    File::open(dir)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Exposure, GitEnvironment};
    use serde_json::json;

    #[test]
    fn output_is_sorted_indented_and_newline_terminated() {
        let value = json!({"b": {"z": 1, "a": [1.0, 1.1]}, "a": null});
        assert_eq!(
            to_canonical_json(&value).unwrap(),
            "{\n  \"a\": null,\n  \"b\": {\n    \"a\": [\n      1.0,\n      1.1\n    ],\n    \"z\": 1\n  }\n}\n"
        );
    }

    #[test]
    fn extra_fields_beside_unit_variants_are_rejected() {
        let error =
            parse_strict::<GitEnvironment>(r#"{"state":"initial","branch":"main"}"#).unwrap_err();
        assert!(error.contains("branch"), "{error}");
        let error =
            parse_strict::<Exposure>(r#"{"type":"cloudflare_public","allowed_users":["mom"]}"#)
                .unwrap_err();
        assert!(error.contains("allowed_users"), "{error}");
    }

    #[test]
    fn atomic_write_keeps_mode_and_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.json");
        write_atomic(&path, b"one", 0o644).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o644);
        fs::set_permissions(&path, Permissions::from_mode(0o664)).unwrap();
        write_atomic(&path, b"two", 0o600).unwrap();
        assert_eq!(mode(&path), 0o664);
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
