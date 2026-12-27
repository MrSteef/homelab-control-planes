use axum::extract::{FromRequest, Request as HttpRequest};
use laravel::{Error, prelude::*};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::error::invalid;

/// The JSON body of a request, read strictly into `T`.
pub struct Body<T>(pub T);

impl<T: DeserializeOwned> FromRequest<()> for Body<T> {
    type Rejection = Error;

    async fn from_request(request: HttpRequest, state: &()) -> laravel::Result<Self> {
        let request = Request::from_request(request, state).await?;
        let body: Value = request.json()?;
        serde_json::from_value(body)
            .map(Self)
            .map_err(|e| invalid(e.to_string()))
    }
}
