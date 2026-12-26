use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use jsonwebtoken::jwk::JwkSet;
use tokio::sync::{Mutex, RwLock};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// Age after which cached keys are refreshed in the background.
const MAX_AGE: Duration = Duration::from_hours(1);
/// Minimum time between requests, so that tokens with made-up key IDs or an
/// unreachable issuer cannot cause a request each.
const COOLDOWN: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, thiserror::Error)]
#[error("cannot load signing keys from {origin}: {message}")]
pub struct JwksError {
    pub origin: String,
    pub message: String,
}

/// Where an issuer's public signing keys come from.
#[async_trait]
pub trait JwksSource: Send + Sync {
    /// The current keys, from a cache where possible.
    async fn keys(&self) -> Result<Arc<JwkSet>, JwksError>;

    /// Called when a token names a key that [`JwksSource::keys`] did not have.
    async fn refresh(&self) -> Result<Arc<JwkSet>, JwksError> {
        self.keys().await
    }
}

/// A fixed key set.
#[derive(Debug, Clone)]
pub struct InMemoryJwksSource {
    keys: Arc<JwkSet>,
}

impl InMemoryJwksSource {
    #[must_use]
    pub fn new(keys: JwkSet) -> Self {
        Self {
            keys: Arc::new(keys),
        }
    }
}

#[async_trait]
impl JwksSource for InMemoryJwksSource {
    async fn keys(&self) -> Result<Arc<JwkSet>, JwksError> {
        Ok(Arc::clone(&self.keys))
    }
}

/// Fetches keys over HTTPS and keeps them in memory.
///
/// Once loaded, keys keep working while the issuer is unreachable: stale keys
/// are returned immediately and refreshed in the background, and a failed
/// refresh leaves them in place.
#[derive(Clone)]
pub struct HttpJwksSource {
    inner: Arc<Inner>,
}

struct Inner {
    url: String,
    client: reqwest::Client,
    max_age: Duration,
    cooldown: Duration,
    cache: RwLock<Option<Cached>>,
    /// Time and error of the last request; held while one is in flight.
    last_attempt: Mutex<Option<Attempt>>,
}

struct Cached {
    keys: Arc<JwkSet>,
    fetched_at: Instant,
}

struct Attempt {
    at: Instant,
    error: Option<JwksError>,
}

impl HttpJwksSource {
    /// # Errors
    ///
    /// If no HTTP client can be created.
    pub fn new(url: impl Into<String>) -> Result<Self, JwksError> {
        Self::with_timing(url, MAX_AGE, COOLDOWN)
    }

    /// Like [`HttpJwksSource::new`] with explicit refresh timing.
    ///
    /// # Errors
    ///
    /// If no HTTP client can be created.
    pub fn with_timing(
        url: impl Into<String>,
        max_age: Duration,
        cooldown: Duration,
    ) -> Result<Self, JwksError> {
        let url = url.into();
        let client = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|e| JwksError {
                origin: url.clone(),
                message: e.to_string(),
            })?;
        Ok(Self {
            inner: Arc::new(Inner {
                url,
                client,
                max_age,
                cooldown,
                cache: RwLock::new(None),
                last_attempt: Mutex::new(None),
            }),
        })
    }
}

#[async_trait]
impl JwksSource for HttpJwksSource {
    async fn keys(&self) -> Result<Arc<JwkSet>, JwksError> {
        let cached = {
            let cache = self.inner.cache.read().await;
            cache.as_ref().map(|cached| {
                let is_stale = cached.fetched_at.elapsed() >= self.inner.max_age;
                (Arc::clone(&cached.keys), is_stale)
            })
        };
        match cached {
            None => self.inner.fetch().await,
            Some((keys, is_stale)) => {
                if is_stale {
                    let inner = Arc::clone(&self.inner);
                    tokio::spawn(async move {
                        if let Err(error) = inner.fetch().await {
                            tracing::warn!(%error, "keeping cached signing keys");
                        }
                    });
                }
                Ok(keys)
            }
        }
    }

    async fn refresh(&self) -> Result<Arc<JwkSet>, JwksError> {
        self.inner.fetch().await
    }
}

impl Inner {
    /// Fetches the keys, unless a request was made within the cooldown. In that
    /// case its outcome is reused, which also merges simultaneous callers.
    async fn fetch(&self) -> Result<Arc<JwkSet>, JwksError> {
        let mut last_attempt = self.last_attempt.lock().await;
        if let Some(attempt) = &*last_attempt
            && attempt.at.elapsed() < self.cooldown
        {
            if let Some(cached) = &*self.cache.read().await {
                return Ok(Arc::clone(&cached.keys));
            }
            if let Some(error) = &attempt.error {
                return Err(error.clone());
            }
        }

        let result = self.request().await;
        *last_attempt = Some(Attempt {
            at: Instant::now(),
            error: result.as_ref().err().cloned(),
        });
        let keys = Arc::new(result?);
        *self.cache.write().await = Some(Cached {
            keys: Arc::clone(&keys),
            fetched_at: Instant::now(),
        });
        // Only now, so that waiting callers find the new keys.
        drop(last_attempt);
        Ok(keys)
    }

    async fn request(&self) -> Result<JwkSet, JwksError> {
        let response = async {
            self.client
                .get(&self.url)
                .send()
                .await?
                .error_for_status()?
                .json::<JwkSet>()
                .await
        };
        let failed = |message: String| JwksError {
            origin: self.url.clone(),
            message,
        };
        let keys = response.await.map_err(|e| failed(e.to_string()))?;
        if keys.keys.is_empty() {
            // Replacing good keys with none would lock everyone out.
            return Err(failed("the key set is empty".into()));
        }
        Ok(keys)
    }
}
