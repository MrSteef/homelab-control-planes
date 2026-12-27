use std::{net::SocketAddr, path::PathBuf};

use secrecy::SecretString;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is not set")]
    Missing(&'static str),
    #[error("APP_HOST={host} and APP_PORT={port} are not an IP address and a port")]
    InvalidAddress { host: String, port: String },
}

pub struct Config {
    /// `APP_HOST` and `APP_PORT`.
    pub address: SocketAddr,
    /// `PRESENCE_API_SECRET`
    pub secret: SecretString,
    /// `PRESENCE_DATABASE_PATH`; created if it does not exist.
    pub database: PathBuf,
}

impl Config {
    /// # Errors
    ///
    /// If a variable is missing or invalid.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let required = |name| {
            lookup(name)
                .filter(|value| !value.is_empty())
                .ok_or(ConfigError::Missing(name))
        };
        let (host, port) = (required("APP_HOST")?, required("APP_PORT")?);
        let address = match (host.parse(), port.parse()) {
            (Ok(host), Ok(port)) => SocketAddr::new(host, port),
            _ => return Err(ConfigError::InvalidAddress { host, port }),
        };
        Ok(Self {
            address,
            secret: required("PRESENCE_API_SECRET")?.into(),
            database: required("PRESENCE_DATABASE_PATH")?.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_secret_is_refused() {
        let config = |secret: &'static str| {
            Config::from_lookup(|name| {
                Some(match name {
                    "APP_HOST" => "127.0.0.1".into(),
                    "APP_PORT" => "3001".into(),
                    "PRESENCE_API_SECRET" => secret.into(),
                    _ => "presence.sqlite".into(),
                })
            })
        };
        assert_eq!(config("s").unwrap().address.to_string(), "127.0.0.1:3001");
        assert!(matches!(
            config(""),
            Err(ConfigError::Missing("PRESENCE_API_SECRET"))
        ));
    }
}
