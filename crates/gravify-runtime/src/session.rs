//! Session lifecycle built strictly on `gravify-api`'s [`SessionManager`].
//!
//! Refresh-token rotation happens exclusively inside [`SessionManager`] under its cross-process
//! named mutex; this module never calls `/api/token` with `refresh_token`.

use gravify_api::session::{
    poll_device_authorization, start_device_login, DeviceAuthorization, DevicePollOutcome, SessionConfig,
    SessionManager, StoredSession, DEFAULT_DEVICE_SCOPES, SLOW_DOWN_INCREMENT,
};
use gravify_api::{ApiError, DeviceAuthFailure};
use gravify_state::SignInProblem;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long the dialog of a locked keyring is waited for.
const UNLOCK_LIMIT: Duration = Duration::from_secs(180);

/// What is known about the stored session at the start.
pub enum Stored {
    Session(StoredSession),
    Nothing,
    /// The keyring did not give the key. See [`SessionController::unlock`].
    Locked,
}

/// Status updates from a device-code sign-in attempt, for the interface to display.
#[derive(Clone, Debug)]
pub enum SignInUpdate {
    Code(DeviceAuthorization),
    Approved,
    Failed(SignInProblem),
}

fn problem(err: &ApiError) -> SignInProblem {
    match err {
        ApiError::Offline(_) => SignInProblem::Offline,
        ApiError::Network(_) => SignInProblem::Other,
        ApiError::NoSecureStorage(_) => SignInProblem::NoSecureStorage,
        ApiError::DeviceAuth(DeviceAuthFailure::Expired) => SignInProblem::Expired,
        ApiError::DeviceAuth(DeviceAuthFailure::Denied) => SignInProblem::Denied,
        _ => SignInProblem::Other,
    }
}

/// Coordinates stored-session startup, interactive sign-in, sign-out, and shutdown flush.
#[derive(Clone)]
pub struct SessionController {
    manager: SessionManager,
}

impl SessionController {
    /// Recovers any interrupted write and reports whether a stored session exists (without refreshing any token).
    /// Does not wait for the user, also when the keyring is locked.
    pub async fn open(config: SessionConfig) -> Result<(Self, Stored), ApiError> {
        let manager = SessionManager::new(config);
        let stored = match manager.load_session().await {
            Err(ApiError::NoSecureStorage(why)) => {
                gravify_log::trouble!("runtime", "The stored session could not be read: {why}");
                Stored::Locked
            }
            stored => stored?.map_or(Stored::Nothing, Stored::Session),
        };
        Ok((Self::from_manager(manager), stored))
    }

    pub fn from_manager(manager: SessionManager) -> Self {
        Self { manager }
    }

    pub fn manager(&self) -> &SessionManager {
        &self.manager
    }

    /// Lets the user open the keyring and reads the stored session again. Whatever goes wrong, its file stays as it is.
    pub async fn unlock(&self) -> Result<StoredSession, ApiError> {
        self.manager.unlock_keyring(UNLOCK_LIMIT).await?;
        self.manager.load_session().await?.ok_or(ApiError::MissingSession)
    }

    /// Stores a new session. A locked keyring is opened by the user first.
    async fn save(&self, session: &StoredSession) -> Result<(), ApiError> {
        match self.manager.save_session(session.clone()).await {
            Err(ApiError::NoSecureStorage(_)) => {
                self.manager.unlock_keyring(UNLOCK_LIMIT).await?;
                self.manager.save_session(session.clone()).await
            }
            done => done,
        }
    }

    /// Reads the stored session on disk without refreshing.
    pub async fn stored_session(&self) -> Result<Option<StoredSession>, ApiError> {
        self.manager.load_session().await
    }

    /// Persists an already-obtained session through [`SessionManager`].
    pub async fn sign_in_with_session(&self, session: StoredSession) -> Result<(), ApiError> {
        self.manager.save_session(session).await
    }

    /// Starts Spotify's OAuth device authorization flow. Calls `on_update` with the user code and
    /// completion result; returns `Ok(stored)` on approval or `Err` on failure.
    pub async fn run_device_sign_in(
        &self,
        scopes: Option<&str>,
        mut on_update: impl FnMut(SignInUpdate) + Send + 'static,
    ) -> Result<StoredSession, ApiError> {
        let config = self.manager.config().clone();
        let scope = scopes.unwrap_or(DEFAULT_DEVICE_SCOPES);
        let auth = start_device_login(&config, scope).await.inspect_err(|err| {
            on_update(SignInUpdate::Failed(problem(err)));
        })?;
        on_update(SignInUpdate::Code(auth.clone()));

        let deadline_ms = now_unix_ms().saturating_add(auth.expires_in.saturating_mul(1000));
        let mut interval = Duration::from_secs(auth.interval.clamp(1, 60));

        loop {
            let left = Duration::from_millis(deadline_ms.saturating_sub(now_unix_ms()));
            tokio::time::sleep(interval.min(left)).await;
            if now_unix_ms() >= deadline_ms {
                let err = ApiError::DeviceAuth(DeviceAuthFailure::Expired);
                on_update(SignInUpdate::Failed(problem(&err)));
                return Err(err);
            }
            let outcome = match poll_device_authorization(&config, &auth.device_code).await {
                Err(ApiError::RateLimited { retry_after }) => {
                    interval = interval.max(retry_after.unwrap_or(interval.saturating_add(SLOW_DOWN_INCREMENT)));
                    DevicePollOutcome::Pending
                }
                Err(err) if is_retryable_poll_error(&err) => DevicePollOutcome::Pending,
                Err(err) => {
                    on_update(SignInUpdate::Failed(problem(&err)));
                    return Err(err);
                }
                Ok(outcome) => outcome,
            };
            match outcome {
                DevicePollOutcome::Pending => {}
                DevicePollOutcome::SlowDown => interval = interval.saturating_add(SLOW_DOWN_INCREMENT),
                DevicePollOutcome::Approved(session) => {
                    self.save(&session).await.inspect_err(|err| {
                        on_update(SignInUpdate::Failed(problem(err)));
                    })?;
                    on_update(SignInUpdate::Approved);
                    return Ok(session);
                }
                DevicePollOutcome::Expired => {
                    let err = ApiError::DeviceAuth(DeviceAuthFailure::Expired);
                    on_update(SignInUpdate::Failed(problem(&err)));
                    return Err(err);
                }
                DevicePollOutcome::Denied => {
                    let err = ApiError::DeviceAuth(DeviceAuthFailure::Denied);
                    on_update(SignInUpdate::Failed(problem(&err)));
                    return Err(err);
                }
            }
        }
    }

    /// See [`SessionManager::name_account`]. Not on a thread that answers are waiting for: it writes to the disk and
    /// may have to wait for a refresh.
    pub fn name_account(&self, sign_in: u64, name: Arc<str>) {
        let (manager, tokio) = (self.manager.clone(), tokio::runtime::Handle::current());
        tokio::task::spawn_blocking(move || {
            if let Err(why) = tokio.block_on(manager.name_account(sign_in, &name)) {
                gravify_log::trouble!("runtime", "The next start will not know whose session this is: {why}");
            }
        });
    }

    pub async fn sign_out(&self) -> Result<(), ApiError> {
        self.manager.logout().await
    }

    /// Waits for any in-flight refresh and flushes any unpersisted rotated token before shutdown.
    pub async fn flush_pending(&self) -> Result<bool, ApiError> {
        self.manager.flush_pending().await
    }
}

fn is_retryable_poll_error(err: &ApiError) -> bool {
    match err {
        ApiError::Network(_) | ApiError::Offline(_) => true,
        ApiError::HttpStatus { status, .. } => matches!(status, 408 | 429 | 500..=599),
        _ => false,
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_of_a_failed_sign_in_is_told() {
        let told = |failure| problem(&ApiError::DeviceAuth(failure));
        assert_eq!(told(DeviceAuthFailure::Expired), SignInProblem::Expired);
        assert_eq!(told(DeviceAuthFailure::Denied), SignInProblem::Denied);
        assert_eq!(problem(&ApiError::Offline("x".into())), SignInProblem::Offline);
        assert_eq!(problem(&ApiError::Network("x".into())), SignInProblem::Other);
        assert_eq!(problem(&ApiError::NoSecureStorage("x".into())), SignInProblem::NoSecureStorage);
        assert_eq!(problem(&ApiError::Decode("x".into())), SignInProblem::Other);
    }

    #[tokio::test]
    async fn a_locked_keyring_starts_signed_out_and_keeps_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = SessionConfig::new(dir.path(), format!("Local\\GravifyTestLocked{}", std::process::id()));
        config.key_store = Some(std::sync::Arc::new(gravify_api::session::UnavailableKeyStore("locked".into())));
        let sealed = r#"{"keyed_v1":"c2VhbGVk"}"#;
        std::fs::write(config.session_path(), sealed).unwrap();
        let (ctrl, stored) = SessionController::open(config.clone()).await.unwrap();
        assert!(matches!(stored, Stored::Locked) && ctrl.unlock().await.is_err());
        assert_eq!(std::fs::read_to_string(config.session_path()).unwrap(), sealed);
    }
}
