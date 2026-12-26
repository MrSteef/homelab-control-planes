//! Write-only access to secrets. Values can be stored and deleted, and their
//! presence checked, but never read back.

use std::{collections::BTreeMap, fmt, io, path::PathBuf};

use async_trait::async_trait;
use homelab_state_core::{canonical, model::Id};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::{AdapterError, now};

pub const DEV_SECRETS_FILE: &str = ".dev-secrets.json";

/// Where a secret lives in `secrets.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SecretPath {
    /// `users.<user>.inboxes.<inbox>`
    Inbox { user: Id, inbox: Id },
    /// `users.<user>.chromebook_password_hash`
    ChromebookPasswordHash { user: Id },
    /// `system.<key>`: tokens that only admins may rotate.
    System { key: Id },
}

impl fmt::Display for SecretPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inbox { user, inbox } => write!(f, "users.{user}.inboxes.{inbox}"),
            Self::ChromebookPasswordHash { user } => {
                write!(f, "users.{user}.chromebook_password_hash")
            }
            Self::System { key } => write!(f, "system.{key}"),
        }
    }
}

impl SecretPath {
    /// Refuses values that must not be stored at this path.
    fn check(&self, value: &SecretString) -> Result<(), AdapterError> {
        let value = value.expose_secret();
        if value.is_empty() {
            return Err(AdapterError::InvalidRequest("the secret is empty".into()));
        }
        // Catches a caller that forgot to hash. crypt(3) hashes look like
        // `$y$...` or `$6$...`.
        if matches!(self, Self::ChromebookPasswordHash { .. })
            && !(value.starts_with('$') && value.matches('$').count() >= 3)
        {
            return Err(AdapterError::InvalidRequest(
                "expected a crypt(3) password hash, not a password".into(),
            ));
        }
        Ok(())
    }
}

#[async_trait]
pub trait SecretsAdapter: Send + Sync {
    /// Creates or replaces a secret.
    async fn put(&self, path: &SecretPath, value: SecretString) -> Result<(), AdapterError>;

    /// Deletes a secret; succeeds if there was none.
    async fn delete(&self, path: &SecretPath) -> Result<(), AdapterError>;

    async fn exists(&self, path: &SecretPath) -> Result<bool, AdapterError>;
}

/// Records *that* a secret was set in a local JSON file. The value itself is
/// discarded; not even its length is kept.
pub struct DevSecretsAdapter {
    file: PathBuf,
    /// Serializes read-modify-write cycles.
    guard: Mutex<()>,
}

const MASK: &str = "********";

#[derive(Serialize, Deserialize)]
struct MaskedSecret {
    value: String,
    updated_at: i64,
}

impl DevSecretsAdapter {
    pub fn new(file: impl Into<PathBuf>) -> Self {
        Self {
            file: file.into(),
            guard: Mutex::new(()),
        }
    }

    fn load(&self) -> Result<BTreeMap<String, MaskedSecret>, AdapterError> {
        match std::fs::read_to_string(&self.file) {
            Ok(json) => serde_json::from_str(&json).map_err(|e| invalid_file(&e)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(e.into()),
        }
    }

    fn save(&self, secrets: &BTreeMap<String, MaskedSecret>) -> Result<(), AdapterError> {
        let json = canonical::to_canonical_json(secrets).map_err(|e| invalid_file(&e))?;
        Ok(canonical::write_atomic(&self.file, json.as_bytes(), 0o600)?)
    }
}

fn invalid_file(error: &serde_json::Error) -> AdapterError {
    AdapterError::External {
        system: DEV_SECRETS_FILE,
        message: error.to_string(),
    }
}

#[async_trait]
impl SecretsAdapter for DevSecretsAdapter {
    async fn put(&self, path: &SecretPath, value: SecretString) -> Result<(), AdapterError> {
        path.check(&value)?;
        let _guard = self.guard.lock().await;
        let mut secrets = self.load()?;
        secrets.insert(
            path.to_string(),
            MaskedSecret {
                value: MASK.into(),
                updated_at: now(),
            },
        );
        self.save(&secrets)
    }

    async fn delete(&self, path: &SecretPath) -> Result<(), AdapterError> {
        let _guard = self.guard.lock().await;
        let mut secrets = self.load()?;
        if secrets.remove(&path.to_string()).is_some() {
            self.save(&secrets)?;
        }
        Ok(())
    }

    async fn exists(&self, path: &SecretPath) -> Result<bool, AdapterError> {
        let _guard = self.guard.lock().await;
        Ok(self.load()?.contains_key(&path.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn id(value: &str) -> Id {
        Id::new(value).unwrap()
    }

    #[tokio::test]
    async fn dev_file_is_private_and_never_contains_the_value() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(DEV_SECRETS_FILE);
        let adapter = DevSecretsAdapter::new(&file);
        let inbox = SecretPath::Inbox {
            user: id("mom"),
            inbox: id("gmail"),
        };
        let token = SecretPath::System {
            key: id("cloudflare-api-token"),
        };
        assert!(!adapter.exists(&inbox).await.unwrap());
        adapter.put(&inbox, "hunter2".into()).await.unwrap();
        adapter.put(&token, "cf-secret".into()).await.unwrap();
        assert!(adapter.exists(&inbox).await.unwrap());

        let json = std::fs::read_to_string(&file).unwrap();
        assert!(json.contains("\"users.mom.inboxes.gmail\""), "{json}");
        assert!(!json.contains("hunter2") && !json.contains("cf-secret"));
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        adapter.delete(&inbox).await.unwrap();
        adapter.delete(&inbox).await.unwrap();
        assert!(!adapter.exists(&inbox).await.unwrap());
        assert!(adapter.exists(&token).await.unwrap());
    }

    #[tokio::test]
    async fn unhashed_chromebook_passwords_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let adapter = DevSecretsAdapter::new(dir.path().join(DEV_SECRETS_FILE));
        let path = SecretPath::ChromebookPasswordHash { user: id("mom") };
        for bad in ["", "hunter2", "$ecret"] {
            let error = adapter.put(&path, bad.into()).await.unwrap_err();
            assert!(matches!(error, AdapterError::InvalidRequest(_)));
        }
        adapter.put(&path, "$y$j9T$salt$hash".into()).await.unwrap();
    }
}
