//! What a commit changed, value by value instead of line by line.
//!
//! Working on parsed JSON makes it possible to show a user exactly their own
//! entries, and nothing of what the same commit did to others.

use std::collections::BTreeSet;

use serde::Serialize;
use serde_json::Value;

use crate::{git::LogViewer, model::Id};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileDiff {
    /// Relative to the repository, such as `data/access.json`.
    pub file: String,
    pub changes: Vec<ValueChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ValueChange {
    /// Object keys from the top of the file.
    pub path: Vec<String>,
    /// `None` if the key did not exist.
    pub before: Option<Value>,
    pub after: Option<Value>,
}

/// Changes between two versions of a file, limited to what `viewer` may see.
/// Arrays are compared as a whole.
pub(crate) fn compare(
    before: Option<&Value>,
    after: Option<&Value>,
    viewer: &LogViewer,
) -> Vec<ValueChange> {
    let mut changes = Vec::new();
    match viewer {
        LogViewer::Admin => collect(before, after, &mut Vec::new(), &mut changes),
        LogViewer::User(id) => collect(
            own_entry(before, id),
            own_entry(after, id),
            &mut vec!["users".to_owned(), id.to_string()],
            &mut changes,
        ),
    }
    changes
}

/// `users.<id>`, the only place where a file holds something of one user.
fn own_entry<'a>(file: Option<&'a Value>, id: &Id) -> Option<&'a Value> {
    file?.get("users")?.get(id.as_str())
}

fn collect(
    before: Option<&Value>,
    after: Option<&Value>,
    path: &mut Vec<String>,
    changes: &mut Vec<ValueChange>,
) {
    if before == after {
        return;
    }
    if let (Some(Value::Object(old)), Some(Value::Object(new))) = (before, after) {
        let keys: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
        for key in keys {
            path.push(key.clone());
            collect(old.get(key), new.get(key), path, changes);
            path.pop();
        }
    } else {
        changes.push(ValueChange {
            path: path.clone(),
            before: before.cloned(),
            after: after.cloned(),
        });
    }
}
