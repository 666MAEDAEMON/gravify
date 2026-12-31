use std::fmt;
use std::time::Duration;

#[derive(Debug)]
pub enum SpotifyError {
    MissingToken,
    Http(reqwest::Error),
    Status { status: u16, body: String },
    RateLimited {
        retry_after: Option<Duration>,
        body: String,
    },
    Json(serde_json::Error),
    Io(std::io::Error),
}

impl SpotifyError {
    pub fn status_code(&self) -> Option<u16> {
        match self {
            SpotifyError::Status { status, .. } => Some(*status),
            SpotifyError::RateLimited { .. } => Some(429),
            _ => None,
        }
    }

    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            SpotifyError::RateLimited { retry_after, .. } => *retry_after,
            _ => None,
        }
    }
}

impl fmt::Display for SpotifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SpotifyError::MissingToken => write!(
                f,
                "no access token: set SPOTIFY_ACCESS_TOKEN or SPOTIFY_TOKEN_FILE"
            ),
            SpotifyError::Http(e) => write!(f, "http error: {e}"),
            SpotifyError::Status { status, body } if body.is_empty() => write!(f, "http status {status}"),
            SpotifyError::Status { status, body } => {
                write!(f, "http status {status}: {}", body.chars().take(300).collect::<String>())
            }
            SpotifyError::RateLimited { body, .. } if body.is_empty() => write!(f, "http status 429"),
            SpotifyError::RateLimited { body, .. } => {
                write!(f, "http status 429: {}", body.chars().take(300).collect::<String>())
            }
            SpotifyError::Json(e) => write!(f, "json error: {e}"),
            SpotifyError::Io(e) => write!(f, "io error: {e}"),
        }
    }
}

impl std::error::Error for SpotifyError {}

impl From<reqwest::Error> for SpotifyError {
    fn from(e: reqwest::Error) -> Self {
        SpotifyError::Http(e)
    }
}

impl From<serde_json::Error> for SpotifyError {
    fn from(e: serde_json::Error) -> Self {
        SpotifyError::Json(e)
    }
}

impl From<std::io::Error> for SpotifyError {
    fn from(e: std::io::Error) -> Self {
        SpotifyError::Io(e)
    }
}
