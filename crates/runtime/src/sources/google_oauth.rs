use super::http;
use crate::{Error, Result, SourceContext};
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use std::{
    fs::File,
    io::{Read, Take},
    os::unix::fs::PermissionsExt,
    path::Path,
    time::{Duration, Instant},
};

const MAX_CREDENTIAL_BYTES: u64 = 64 * 1024;

#[derive(Deserialize)]
pub(super) struct Credentials {
    pub(super) client_id: String,
    pub(super) client_secret: String,
    pub(super) refresh_token: String,
}

impl Credentials {
    pub(super) fn read(path: &Path) -> Result<Self> {
        let read_error = || Error::config("Cannot read Google credentials file");
        if !path.metadata().map_err(|_| read_error())?.is_file() {
            return Err(Error::config(
                "Google credentials require a private regular file",
            ));
        }
        let file = File::open(path).map_err(|_| read_error())?;
        let metadata = file.metadata().map_err(|_| read_error())?;
        if !metadata.is_file() || metadata.permissions().mode() & 0o077 != 0 {
            return Err(Error::config(
                "Google credentials require a private regular file",
            ));
        }
        let mut input: Take<File> = file.take(MAX_CREDENTIAL_BYTES + 1);
        let mut bytes = Vec::new();
        input.read_to_end(&mut bytes).map_err(|_| read_error())?;
        if bytes.len() as u64 > MAX_CREDENTIAL_BYTES {
            return Err(Error::config(
                "Google credentials file exceeds the size limit",
            ));
        }
        let credentials: Self = serde_json::from_slice(&bytes)
            .map_err(|_| Error::config("Invalid Google credentials file"))?;
        if [
            &credentials.client_id,
            &credentials.client_secret,
            &credentials.refresh_token,
        ]
        .iter()
        .any(|field| field.trim().is_empty())
        {
            return Err(Error::config("Missing Google credential fields"));
        }
        Ok(credentials)
    }
}

pub(super) struct GoogleOAuth {
    credentials: Credentials,
    auth_code: &'static str,
    token_url: String,
    token: Option<Token>,
}

struct Token {
    value: String,
    expires: Instant,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default = "default_expiry")]
    expires_in: u64,
}

fn default_expiry() -> u64 {
    3600
}

impl GoogleOAuth {
    pub(super) fn new(credentials: Credentials, auth_code: &'static str) -> Self {
        Self {
            credentials,
            auth_code,
            token_url: "https://oauth2.googleapis.com/token".into(),
            token: None,
        }
    }

    #[cfg(test)]
    pub(super) fn with_token_url(mut self, url: String) -> Self {
        self.token_url = url;
        self
    }

    pub(super) fn invalidate(&mut self) {
        self.token = None;
    }

    pub(super) async fn token(&mut self, client: &Client, context: &SourceContext) -> Result<&str> {
        if self
            .token
            .as_ref()
            .is_none_or(|token| token.expires <= Instant::now())
        {
            let response = http::send(
                client.post(&self.token_url).form(&[
                    ("client_id", self.credentials.client_id.as_str()),
                    ("client_secret", self.credentials.client_secret.as_str()),
                    ("refresh_token", self.credentials.refresh_token.as_str()),
                    ("grant_type", "refresh_token"),
                ]),
                context,
            )
            .await?;
            match response.status() {
                StatusCode::BAD_REQUEST
                | StatusCode::UNAUTHORIZED
                | StatusCode::FORBIDDEN
                | StatusCode::NOT_FOUND => {
                    return Err(Error::new(
                        self.auth_code,
                        "Google credentials require authorization",
                    ));
                }
                status if status.is_server_error() => return Err(http::unavailable()),
                status if !status.is_success() => {
                    return Err(Error::new(
                        "upstream_response",
                        "Google returned an unexpected token response",
                    ));
                }
                _ => {}
            }
            let data: TokenResponse = http::read(response, context).await?;
            if data.access_token.is_empty() {
                return Err(Error::new(
                    "upstream_response",
                    "Google returned no access token",
                ));
            }
            let expires_in = data.expires_in.clamp(1, 86_400);
            self.token = Some(Token {
                value: data.access_token,
                expires: Instant::now() + Duration::from_secs(expires_in.saturating_sub(30).max(1)),
            });
        }
        Ok(&self.token.as_ref().expect("access token").value)
    }
}
