//! The HTTP API of `apps/presence`: its wire types and a client.

use std::time::Duration;

use async_trait::async_trait;
use homelab_state_core::model::Id;
use reqwest::{Client, RequestBuilder, StatusCode, Url};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{AdapterError, config::SelectorError};

pub const SECRET_HEADER: &str = "x-presence-secret";

/// Pages wait for this service, so it has to give up quickly.
const TIMEOUT: Duration = Duration::from_secs(3);

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// How long ago something was last seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Recency {
    /// Under 5 minutes ago.
    Online,
    /// Under 24 hours ago.
    Today,
    /// Under 7 days ago.
    Recent,
    Older,
    Never,
}

impl Recency {
    #[must_use]
    pub fn of(last_seen_at: Option<i64>, now: i64) -> Self {
        let Some(age) = last_seen_at.map(|at| now.saturating_sub(at)) else {
            return Self::Never;
        };
        if age < 5 * MINUTE {
            Self::Online
        } else if age < DAY {
            Self::Today
        } else if age < 7 * DAY {
            Self::Recent
        } else {
            Self::Older
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetType {
    Device,
    WebApp,
}

impl TargetType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::WebApp => "web_app",
        }
    }
}

/// `POST /api/heartbeat`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Heartbeat {
    pub user_id: Id,
    pub target_type: TargetType,
    /// A device ID, or for a web app the name of a core service (`settings`) or
    /// `project:<id>`.
    pub target_id: String,
    /// The `homelab-core` commit that a device runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_commit_sha: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatReceipt {
    /// `false` if an earlier heartbeat of the last minute already covers it.
    pub recorded: bool,
}

/// `GET /api/matrix`. Times are Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Matrix {
    pub generated_at: i64,
    pub devices: Grid,
    pub web_apps: Grid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grid {
    pub columns: Vec<Column>,
    /// One per user, disabled users included.
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    pub target_id: String,
    pub display_name: String,
    /// The latest of the column.
    pub last_seen_at: Option<i64>,
    pub recency: Recency,
    /// The commit a device reported last, whoever used it.
    pub device_commit_sha: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub user_id: Id,
    pub display_name: String,
    pub enabled: bool,
    /// The latest of the row.
    pub last_seen_at: Option<i64>,
    pub recency: Recency,
    /// In the order of [`Grid::columns`].
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub last_seen_at: Option<i64>,
    pub recency: Recency,
}

/// `GET /api/user/{user_id}/devices`: the devices this user has been seen on,
/// latest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserDevices {
    pub devices: Vec<DeviceSync>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSync {
    pub device_id: Id,
    pub display_name: String,
    pub last_seen_at: i64,
    pub recency: Recency,
    pub device_commit_sha: Option<String>,
}

#[async_trait]
pub trait PresenceAdapter: Send + Sync {
    async fn matrix(&self) -> Result<Matrix, AdapterError>;

    async fn user_devices(&self, user: &Id) -> Result<UserDevices, AdapterError>;

    async fn heartbeat(&self, heartbeat: &Heartbeat) -> Result<HeartbeatReceipt, AdapterError>;
}

/// Talks to a running `apps/presence`.
pub struct HttpPresenceClient {
    base: Url,
    secret: SecretString,
    client: Client,
}

impl HttpPresenceClient {
    /// Reads `PRESENCE_API_URL` and `PRESENCE_API_SECRET`.
    ///
    /// # Errors
    ///
    /// If a variable is missing or not valid, or no HTTP client can be created.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, SelectorError> {
        let required = |variable, expected| {
            lookup(variable)
                .filter(|value| !value.is_empty())
                .ok_or(SelectorError::Missing { variable, expected })
        };
        let expected = "the URL of apps/presence, such as http://127.0.0.1:3001";
        let url = required("PRESENCE_API_URL", expected)?;
        let base = Url::parse(&url)
            .ok()
            .filter(|url| !url.cannot_be_a_base())
            .ok_or(SelectorError::Invalid {
                variable: "PRESENCE_API_URL",
                value: url,
                expected,
            })?;
        let secret = required(
            "PRESENCE_API_SECRET",
            "the secret shared with apps/presence",
        )?;
        let client = Client::builder()
            .timeout(TIMEOUT)
            .build()
            .map_err(|e| SelectorError::Setup(e.to_string()))?;
        Ok(Self {
            base,
            secret: secret.into(),
            client,
        })
    }

    fn url(&self, path: &[&str]) -> Url {
        let mut url = self.base.clone();
        if let Ok(mut segments) = url.path_segments_mut() {
            segments.pop_if_empty().push("api").extend(path);
        }
        url
    }

    async fn send<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T, AdapterError> {
        let failed = |message: String| AdapterError::External {
            system: "Presence service",
            message,
        };
        let response = request
            .header(SECRET_HEADER, self.secret.expose_secret())
            .send()
            .await
            .map_err(|e| failed(e.without_url().to_string()))?;
        match response.status() {
            status if status.is_success() => response
                .json()
                .await
                .map_err(|e| failed(e.without_url().to_string())),
            StatusCode::NOT_FOUND => Err(AdapterError::NotFound("the user".into())),
            status => Err(failed(format!("HTTP {status}"))),
        }
    }
}

#[async_trait]
impl PresenceAdapter for HttpPresenceClient {
    async fn matrix(&self) -> Result<Matrix, AdapterError> {
        self.send(self.client.get(self.url(&["matrix"]))).await
    }

    async fn user_devices(&self, user: &Id) -> Result<UserDevices, AdapterError> {
        let url = self.url(&["user", user.as_str(), "devices"]);
        self.send(self.client.get(url)).await
    }

    async fn heartbeat(&self, heartbeat: &Heartbeat) -> Result<HeartbeatReceipt, AdapterError> {
        let url = self.url(&["heartbeat"]);
        self.send(self.client.post(url).json(heartbeat)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recency_buckets_have_exclusive_upper_bounds() {
        let now = 100 * DAY;
        let after = |age: i64| Recency::of(Some(now.saturating_sub(age)), now);
        assert_eq!(after(5 * MINUTE - 1), Recency::Online);
        assert_eq!(after(5 * MINUTE), Recency::Today);
        assert_eq!(after(DAY - 1), Recency::Today);
        assert_eq!(after(DAY), Recency::Recent);
        assert_eq!(after(7 * DAY - 1), Recency::Recent);
        assert_eq!(after(7 * DAY), Recency::Older);
        assert_eq!(Recency::of(None, now), Recency::Never);
        // Clocks of two machines can differ a little.
        assert_eq!(after(-30), Recency::Online);
    }
}
