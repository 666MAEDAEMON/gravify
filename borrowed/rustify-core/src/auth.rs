//! Access token bridge into the borrowed engine. All sign-in, session storage,
//! and refresh-token rotation live in `gravify-api`.

use crate::error::SpotifyError;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Where tokens come from when `gravify-api` owns the login. Such a session never
/// refreshes or stores anything itself, so that one refresh token has one user.
pub trait TokenSource: Send + Sync {
    fn token(&self) -> TokenAnswer<'_>;
    /// `failed` was refused. Answers with a newer one.
    fn replace(&self, failed: String) -> TokenAnswer<'_>;
}

pub type TokenAnswer<'a> = Pin<Box<dyn Future<Output = Result<String, SpotifyError>> + Send + 'a>>;

enum Backend {
    Source(Arc<dyn TokenSource>),
    Static(String),
}

struct SessionInner {
    backend: Backend,
    username: Option<String>,
}

/// Shared Spotify access token handle handed to `ApiClient` / `rustify-player`.
#[derive(Clone)]
pub struct AuthSession {
    inner: Arc<SessionInner>,
}

impl fmt::Debug for AuthSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AuthSession(<redacted>)")
    }
}

impl AuthSession {
    /// A session that asks `source` for every token.
    pub fn from_source(username: Option<String>, source: Arc<dyn TokenSource>) -> Self {
        Self {
            inner: Arc::new(SessionInner {
                backend: Backend::Source(source),
                username,
            }),
        }
    }

    /// Static access token supplied by the caller (e.g. `playback_probe`).
    pub fn from_access_token(access_token: String, username: Option<String>) -> Self {
        Self {
            inner: Arc::new(SessionInner {
                backend: Backend::Static(access_token),
                username,
            }),
        }
    }

    pub fn username(&self) -> Option<String> {
        self.inner.username.clone()
    }

    /// Forces a refresh through the backing token source.
    pub async fn refresh(&self) -> Result<String, SpotifyError> {
        match &self.inner.backend {
            Backend::Source(source) => {
                let current = source.token().await?;
                source.replace(current).await
            }
            Backend::Static(_) => Err(SpotifyError::MissingToken),
        }
    }

    /// Returns a valid access token.
    pub async fn token(&self) -> Result<String, SpotifyError> {
        match &self.inner.backend {
            Backend::Source(source) => source.token().await,
            Backend::Static(token) if !token.is_empty() => Ok(token.clone()),
            Backend::Static(_) => Err(SpotifyError::MissingToken),
        }
    }

    /// Called after an HTTP 401. Asks the backing token source to replace `failed_token`.
    pub async fn refresh_after_unauthorized(&self, failed_token: &str) -> Result<String, SpotifyError> {
        match &self.inner.backend {
            Backend::Source(source) => source.replace(failed_token.to_owned()).await,
            Backend::Static(token) => Ok(token.clone()),
        }
    }
}
