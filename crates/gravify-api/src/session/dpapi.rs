//! Protected session envelope encoding across platforms:
//! - Windows: DPAPI (`{"dpapi_v1":"<base64>"}`, no extra entropy).
//! - Linux: 256-bit key in the Freedesktop Secret Service + AES-256-GCM (`{"secret_service_v1":"<base64>"}`).
//! - macOS: 256-bit key in the macOS Keychain + AES-256-GCM (`{"keychain_v1":"<base64>"}`).
//!
//! Never falls back to unencrypted storage when the system keyring is unavailable.

use crate::error::ApiError;
use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::time::Duration;
use zeroize::Zeroizing;

#[cfg(windows)]
use std::ptr::{null, null_mut};
#[cfg(windows)]
use windows_sys::Win32::Foundation::LocalFree;
#[cfg(windows)]
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
#[cfg(windows)]
use zeroize::Zeroize;

#[cfg(windows)]
#[derive(Serialize, Deserialize)]
struct DpapiEnvelope {
    dpapi_v1: String,
}

#[derive(Serialize, Deserialize)]
struct KeyedEnvelope {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secret_service_v1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    keychain_v1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    keyed_v1: Option<String>,
}

/// Provides a 256-bit encryption key backed by a secure store (OS keyring in production,
/// or an explicit store in headless tests).
#[async_trait]
pub trait SecretKeyStore: Send + Sync {
    /// Returns the existing key if stored, `Ok(None)` if not created yet, or `Err(ApiError::NoSecureStorage)`
    /// if the keyring is unavailable or locked. Never asks the user.
    fn load_key(&self) -> Result<Option<[u8; 32]>, ApiError>;

    /// Returns the existing key, or creates and persists a fresh random key in the store.
    fn load_or_create_key(&self) -> Result<[u8; 32], ApiError>;

    /// Lets the user open a locked keyring and waits for the answer, at most as long as `limit`. After `Ok` the key
    /// can be read or created.
    async fn unlock(&self, _limit: Duration) -> Result<(), ApiError> {
        Err(ApiError::NoSecureStorage("this keyring has no dialog to unlock it".into()))
    }

    /// Envelope kind used for serialization (`"secret_service_v1"`, `"keychain_v1"`, or `"keyed_v1"`).
    fn kind(&self) -> &'static str {
        "keyed_v1"
    }
}

/// In-memory key store for tests on headless systems without a keyring daemon.
#[derive(Clone)]
pub struct InMemoryKeyStore {
    key: Zeroizing<[u8; 32]>,
}

impl InMemoryKeyStore {
    pub fn new(key: [u8; 32]) -> Self {
        Self { key: Zeroizing::new(key) }
    }

    pub fn random() -> Self {
        let mut key = [0u8; 32];
        SystemRandom::new().fill(&mut key).expect("system RNG");
        Self::new(key)
    }
}

impl SecretKeyStore for InMemoryKeyStore {
    fn load_key(&self) -> Result<Option<[u8; 32]>, ApiError> {
        Ok(Some(*self.key))
    }

    fn load_or_create_key(&self) -> Result<[u8; 32], ApiError> {
        Ok(*self.key)
    }
}

/// Always reports that secure storage is unavailable (for testing error handling).
#[derive(Clone, Debug)]
pub struct UnavailableKeyStore(pub String);

impl SecretKeyStore for UnavailableKeyStore {
    fn load_key(&self) -> Result<Option<[u8; 32]>, ApiError> {
        Err(ApiError::NoSecureStorage(self.0.clone()))
    }

    fn load_or_create_key(&self) -> Result<[u8; 32], ApiError> {
        Err(ApiError::NoSecureStorage(self.0.clone()))
    }
}

/// Encodes `value` into the on-disk protected JSON envelope using the platform default backend.
pub fn encode_protected<T: Serialize>(value: &T) -> Result<Vec<u8>, ApiError> {
    encode_protected_with(value, None)
}

/// Decodes a protected session file produced by [`encode_protected`] using the platform default backend.
pub fn decode_protected<T: DeserializeOwned>(raw: Vec<u8>) -> Result<T, ApiError> {
    decode_protected_with(raw, None)
}

pub(crate) fn encode_protected_with<T: Serialize>(
    value: &T,
    key_store: Option<&dyn SecretKeyStore>,
) -> Result<Vec<u8>, ApiError> {
    let plaintext = Zeroizing::new(
        serde_json::to_vec(value).map_err(|e| ApiError::SessionStorage(format!("serialize session failed: {e}")))?,
    );
    if let Some(store) = key_store {
        return encode_with_key_store(&plaintext, store);
    }
    #[cfg(windows)]
    {
        let ciphertext = dpapi_transform(&plaintext, true)?;
        let envelope = DpapiEnvelope { dpapi_v1: STANDARD.encode(&*ciphertext) };
        serde_json::to_vec(&envelope)
            .map_err(|e| ApiError::SessionStorage(format!("encode dpapi envelope failed: {e}")))
    }
    #[cfg(target_os = "linux")]
    {
        encode_with_key_store(&plaintext, &linux::SecretServiceStore)
    }
    #[cfg(target_os = "macos")]
    {
        encode_with_key_store(&plaintext, &macos::KeychainStore)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = plaintext;
        Err(ApiError::NoSecureStorage("no system keyring backend on this platform".into()))
    }
}

pub(crate) fn decode_protected_with<T: DeserializeOwned>(
    raw: Vec<u8>,
    key_store: Option<&dyn SecretKeyStore>,
) -> Result<T, ApiError> {
    let raw = Zeroizing::new(raw);
    if let Some(store) = key_store {
        let plaintext = decode_with_key_store(&raw, store)?;
        return serde_json::from_slice(&plaintext)
            .map_err(|_| ApiError::SessionStorage("corrupt session payload".into()));
    }
    #[cfg(windows)]
    {
        let envelope: DpapiEnvelope = serde_json::from_slice(&raw)
            .map_err(|_| ApiError::SessionStorage("invalid dpapi_v1 session envelope".into()))?;
        let encrypted = STANDARD
            .decode(envelope.dpapi_v1.trim())
            .map_err(|_| ApiError::SessionStorage("invalid base64 in dpapi_v1".into()))?;
        let plaintext = dpapi_transform(&encrypted, false)?;
        serde_json::from_slice(&plaintext).map_err(|_| ApiError::SessionStorage("corrupt session payload".into()))
    }
    #[cfg(target_os = "linux")]
    {
        let plaintext = decode_with_key_store(&raw, &linux::SecretServiceStore)?;
        serde_json::from_slice(&plaintext).map_err(|_| ApiError::SessionStorage("corrupt session payload".into()))
    }
    #[cfg(target_os = "macos")]
    {
        let plaintext = decode_with_key_store(&raw, &macos::KeychainStore)?;
        serde_json::from_slice(&plaintext).map_err(|_| ApiError::SessionStorage("corrupt session payload".into()))
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = raw;
        Err(ApiError::NoSecureStorage("no system keyring backend on this platform".into()))
    }
}

/// Asks for the keyring of the platform, or for `key_store`, to be unlocked.
pub(crate) async fn unlock(key_store: Option<&dyn SecretKeyStore>, limit: Duration) -> Result<(), ApiError> {
    #[cfg(target_os = "linux")]
    let key_store = key_store.or(Some(&linux::SecretServiceStore));
    match key_store {
        Some(store) => store.unlock(limit).await,
        None => Err(ApiError::NoSecureStorage("this keyring has no dialog to unlock it".into())),
    }
}

fn encode_with_key_store(plaintext: &[u8], store: &dyn SecretKeyStore) -> Result<Vec<u8>, ApiError> {
    let key = Zeroizing::new(store.load_or_create_key()?);
    let sealed = seal_with_key(&key, plaintext)?;
    let encoded = STANDARD.encode(&sealed);
    let envelope = match store.kind() {
        "secret_service_v1" => KeyedEnvelope { secret_service_v1: Some(encoded), keychain_v1: None, keyed_v1: None },
        "keychain_v1" => KeyedEnvelope { secret_service_v1: None, keychain_v1: Some(encoded), keyed_v1: None },
        _ => KeyedEnvelope { secret_service_v1: None, keychain_v1: None, keyed_v1: Some(encoded) },
    };
    serde_json::to_vec(&envelope).map_err(|e| ApiError::SessionStorage(format!("encode session envelope failed: {e}")))
}

fn decode_with_key_store(raw: &[u8], store: &dyn SecretKeyStore) -> Result<Zeroizing<Vec<u8>>, ApiError> {
    let envelope: KeyedEnvelope = serde_json::from_slice(raw)
        .map_err(|_| ApiError::SessionStorage("invalid encrypted session envelope".into()))?;
    let payload = envelope
        .secret_service_v1
        .or(envelope.keychain_v1)
        .or(envelope.keyed_v1)
        .ok_or_else(|| ApiError::SessionStorage("missing encrypted payload in session envelope".into()))?;
    let blob = STANDARD
        .decode(payload.trim())
        .map_err(|_| ApiError::SessionStorage("invalid base64 in session envelope".into()))?;
    let key = Zeroizing::new(
        store
            .load_key()?
            .ok_or_else(|| ApiError::SessionStorage("session encryption key is missing from keyring".into()))?,
    );
    open_with_key(&key, &blob)
}

fn seal_with_key(key_bytes: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, ApiError> {
    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| ApiError::SessionStorage("invalid AES-256-GCM key".into()))?;
    let key = LessSafeKey::new(unbound);
    let mut nonce_bytes = [0u8; NONCE_LEN];
    SystemRandom::new()
        .fill(&mut nonce_bytes)
        .map_err(|_| ApiError::SessionStorage("failed to generate encryption nonce".into()))?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut in_out = plaintext.to_vec();
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| ApiError::SessionStorage("AES-256-GCM encryption failed".into()))?;
    let mut out = Vec::with_capacity(NONCE_LEN + in_out.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&in_out);
    Ok(out)
}

fn open_with_key(key_bytes: &[u8; 32], blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, ApiError> {
    if blob.len() <= NONCE_LEN {
        return Err(ApiError::SessionStorage("encrypted session payload is truncated".into()));
    }
    let (nonce_slice, ciphertext) = blob.split_at(NONCE_LEN);
    let mut nonce_bytes = [0u8; NONCE_LEN];
    nonce_bytes.copy_from_slice(nonce_slice);
    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| ApiError::SessionStorage("invalid AES-256-GCM key".into()))?;
    let key = LessSafeKey::new(unbound);
    let mut in_out = Zeroizing::new(ciphertext.to_vec());
    let plain_len = key
        .open_in_place(Nonce::assume_unique_for_key(nonce_bytes), Aad::empty(), &mut in_out)
        .map_err(|_| ApiError::SessionStorage("session decryption failed".into()))?
        .len();
    in_out.truncate(plain_len);
    Ok(in_out)
}

#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn decode_stored_key(raw: &[u8]) -> Result<[u8; 32], ApiError> {
    if raw.len() == 32 {
        let mut out = [0u8; 32];
        out.copy_from_slice(raw);
        return Ok(out);
    }
    let text = std::str::from_utf8(raw).map_err(|_| ApiError::SessionStorage("corrupt keyring key".into()))?;
    let decoded =
        STANDARD.decode(text.trim()).map_err(|_| ApiError::SessionStorage("corrupt base64 keyring key".into()))?;
    let arr: [u8; 32] =
        decoded.try_into().map_err(|_| ApiError::SessionStorage("unexpected keyring key length".into()))?;
    Ok(arr)
}

#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn generate_key() -> Result<([u8; 32], Zeroizing<String>), ApiError> {
    let mut key = [0u8; 32];
    SystemRandom::new()
        .fill(&mut key)
        .map_err(|_| ApiError::SessionStorage("failed to generate session encryption key".into()))?;
    let encoded = Zeroizing::new(STANDARD.encode(key));
    Ok((key, encoded))
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{decode_stored_key, generate_key, SecretKeyStore};
    use crate::error::ApiError;
    use async_trait::async_trait;
    use futures_util::StreamExt;
    use std::collections::HashMap;
    use std::time::Duration;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
    use zeroize::Zeroizing;

    const SERVICE: &str = "org.freedesktop.secrets";
    const SERVICE_PATH: &str = "/org/freedesktop/secrets";
    const DEFAULT_COLLECTION: &str = "/org/freedesktop/secrets/aliases/default";
    const IFACE_SERVICE: &str = "org.freedesktop.Secret.Service";
    const IFACE_COLLECTION: &str = "org.freedesktop.Secret.Collection";
    const IFACE_ITEM: &str = "org.freedesktop.Secret.Item";
    const IFACE_SESSION: &str = "org.freedesktop.Secret.Session";
    const IFACE_PROMPT: &str = "org.freedesktop.Secret.Prompt";

    pub(super) struct SecretServiceStore;

    fn attrs() -> HashMap<&'static str, &'static str> {
        HashMap::from([("application", "gravify"), ("kind", "session-key")])
    }

    fn connect() -> Result<(Connection, OwnedObjectPath), ApiError> {
        let conn = Connection::session()
            .map_err(|e| ApiError::NoSecureStorage(format!("D-Bus session bus unavailable: {e}")))?;
        let service = Proxy::new(&conn, SERVICE, SERVICE_PATH, IFACE_SERVICE)
            .map_err(|e| ApiError::NoSecureStorage(format!("Secret Service unavailable: {e}")))?;
        let (_, session): (OwnedValue, OwnedObjectPath) = service
            .call("OpenSession", &("plain", Value::from("")))
            .map_err(|e| ApiError::NoSecureStorage(format!("Secret Service OpenSession failed: {e}")))?;
        Ok((conn, session))
    }

    fn close_session(conn: &Connection, session: &OwnedObjectPath) {
        if let Ok(proxy) = Proxy::new(conn, SERVICE, session.as_ref(), IFACE_SESSION) {
            let _: Result<(), _> = proxy.call("Close", &());
        }
    }

    /// Works without a dialog when the keyring is open already.
    fn unlock_one(service: &Proxy<'_>, path: &ObjectPath<'_>) -> Result<bool, ApiError> {
        let (unlocked, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = service
            .call("Unlock", &(vec![path],))
            .map_err(|e| ApiError::NoSecureStorage(format!("Secret Service Unlock failed: {e}")))?;
        if !unlocked.is_empty() {
            return Ok(true);
        }
        if prompt.as_str() == "/" {
            return Ok(false);
        }
        Err(ApiError::NoSecureStorage("Secret Service keyring is locked".into()))
    }

    /// Shows the dialog of the keyring, if there is something to unlock, and waits until it is closed.
    async fn ask_for(conn: &zbus::Connection) -> Result<(), ApiError> {
        let failed = |e: zbus::Error| ApiError::NoSecureStorage(format!("Secret Service unlock failed: {e}"));
        let service = zbus::Proxy::new(conn, SERVICE, SERVICE_PATH, IFACE_SERVICE).await.map_err(failed)?;
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
            service.call("SearchItems", &(attrs(),)).await.map_err(failed)?;
        if !unlocked.is_empty() {
            return Ok(());
        }
        let collection = || OwnedObjectPath::try_from(DEFAULT_COLLECTION).expect("a valid path");
        let path = locked.into_iter().next().unwrap_or_else(collection);
        let (unlocked, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) =
            service.call("Unlock", &(vec![path],)).await.map_err(failed)?;
        if !unlocked.is_empty() {
            return Ok(());
        }
        if prompt.as_str() == "/" {
            return Err(ApiError::NoSecureStorage("Secret Service keyring could not be unlocked".into()));
        }
        let prompt = zbus::Proxy::new(conn, SERVICE, prompt, IFACE_PROMPT).await.map_err(failed)?;
        // Listens before it asks, so that a quick answer is not missed.
        let mut completed = prompt.receive_signal("Completed").await.map_err(failed)?;
        prompt.call::<_, _, ()>("Prompt", &("",)).await.map_err(failed)?;
        let Some(answer) = completed.next().await else {
            return Err(ApiError::NoSecureStorage("the Secret Service went away".into()));
        };
        let (dismissed, _): (bool, OwnedValue) = answer.body().deserialize().map_err(failed)?;
        if dismissed {
            return Err(ApiError::NoSecureStorage("the keyring stays locked, as the user wished".into()));
        }
        Ok(())
    }

    fn find_key(conn: &Connection, session: &OwnedObjectPath) -> Result<Option<[u8; 32]>, ApiError> {
        let service = Proxy::new(conn, SERVICE, SERVICE_PATH, IFACE_SERVICE)
            .map_err(|e| ApiError::NoSecureStorage(format!("Secret Service unavailable: {e}")))?;
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = service
            .call("SearchItems", &(attrs(),))
            .map_err(|e| ApiError::NoSecureStorage(format!("Secret Service SearchItems failed: {e}")))?;
        let item_path = if let Some(path) = unlocked.into_iter().next() {
            path
        } else if let Some(path) = locked.into_iter().next() {
            if !unlock_one(&service, &path)? {
                return Err(ApiError::NoSecureStorage("Secret Service item could not be unlocked".into()));
            }
            path
        } else {
            return Ok(None);
        };
        let item = Proxy::new(conn, SERVICE, item_path.as_ref(), IFACE_ITEM)
            .map_err(|e| ApiError::NoSecureStorage(format!("Secret Service item proxy failed: {e}")))?;
        let (_sess, _params, secret, _mime): (OwnedObjectPath, Vec<u8>, Vec<u8>, String) = item
            .call("GetSecret", &(session.as_ref(),))
            .map_err(|e| ApiError::NoSecureStorage(format!("Secret Service GetSecret failed: {e}")))?;
        let secret = Zeroizing::new(secret);
        Ok(Some(decode_stored_key(&secret)?))
    }

    #[async_trait]
    impl SecretKeyStore for SecretServiceStore {
        /// The service closes the dialog when the connection that asked for it ends. So it stays open until the answer.
        async fn unlock(&self, limit: Duration) -> Result<(), ApiError> {
            let conn = zbus::Connection::session()
                .await
                .map_err(|e| ApiError::NoSecureStorage(format!("D-Bus session bus unavailable: {e}")))?;
            let answer = tokio::time::timeout(limit, ask_for(&conn)).await;
            let _ = conn.close().await;
            answer.unwrap_or_else(|_| Err(ApiError::NoSecureStorage("nobody unlocked the keyring".into())))
        }

        fn kind(&self) -> &'static str {
            "secret_service_v1"
        }

        fn load_key(&self) -> Result<Option<[u8; 32]>, ApiError> {
            let (conn, session) = connect()?;
            let result = find_key(&conn, &session);
            close_session(&conn, &session);
            result
        }

        fn load_or_create_key(&self) -> Result<[u8; 32], ApiError> {
            let (conn, session) = connect()?;
            let res = (|| {
                if let Some(existing) = find_key(&conn, &session)? {
                    return Ok(existing);
                }
                let service = Proxy::new(&conn, SERVICE, SERVICE_PATH, IFACE_SERVICE)
                    .map_err(|e| ApiError::NoSecureStorage(format!("Secret Service unavailable: {e}")))?;
                let default_path = ObjectPath::try_from(DEFAULT_COLLECTION)
                    .map_err(|e| ApiError::NoSecureStorage(format!("invalid collection path: {e}")))?;
                let _ = unlock_one(&service, &default_path)?;
                let (key, encoded) = generate_key()?;
                let collection = Proxy::new(&conn, SERVICE, DEFAULT_COLLECTION, IFACE_COLLECTION).map_err(|e| {
                    ApiError::NoSecureStorage(format!("default Secret Service collection unavailable: {e}"))
                })?;
                let mut props: HashMap<&str, Value<'_>> = HashMap::new();
                props.insert("org.freedesktop.Secret.Item.Label", Value::from("gravify session key"));
                props.insert("org.freedesktop.Secret.Item.Attributes", Value::from(attrs()));
                let secret = (session.as_ref(), Vec::<u8>::new(), encoded.as_bytes().to_vec(), "text/plain");
                let (created, prompt): (OwnedObjectPath, OwnedObjectPath) = collection
                    .call("CreateItem", &(props, secret, true))
                    .map_err(|e| ApiError::NoSecureStorage(format!("Secret Service CreateItem failed: {e}")))?;
                if created.as_str() == "/" && prompt.as_str() != "/" {
                    return Err(ApiError::NoSecureStorage(
                        "Secret Service keyring requires unlocking before saving the session".into(),
                    ));
                }
                Ok(key)
            })();
            close_session(&conn, &session);
            res
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{decode_stored_key, generate_key, SecretKeyStore};
    use crate::error::ApiError;
    use security_framework::passwords::{get_generic_password, set_generic_password};
    use zeroize::Zeroizing;

    const SERVICE: &str = "com.loreanxavier.gravify";
    const ACCOUNT: &str = "session-key";
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

    pub(super) struct KeychainStore;

    impl SecretKeyStore for KeychainStore {
        fn kind(&self) -> &'static str {
            "keychain_v1"
        }

        fn load_key(&self) -> Result<Option<[u8; 32]>, ApiError> {
            match get_generic_password(SERVICE, ACCOUNT) {
                Ok(bytes) => {
                    let bytes = Zeroizing::new(bytes);
                    Ok(Some(decode_stored_key(&bytes)?))
                }
                Err(err) if err.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
                Err(err) => Err(ApiError::NoSecureStorage(format!("macOS Keychain read failed: {err}"))),
            }
        }

        fn load_or_create_key(&self) -> Result<[u8; 32], ApiError> {
            if let Some(existing) = self.load_key()? {
                return Ok(existing);
            }
            let (key, encoded) = generate_key()?;
            set_generic_password(SERVICE, ACCOUNT, encoded.as_bytes())
                .map_err(|err| ApiError::NoSecureStorage(format!("macOS Keychain write failed: {err}")))?;
            Ok(key)
        }
    }
}

#[cfg(windows)]
fn dpapi_transform(input_bytes: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>, ApiError> {
    let cb_data: u32 = input_bytes
        .len()
        .try_into()
        .map_err(|_| ApiError::SessionStorage("session payload exceeds DPAPI size limit".into()))?;
    let input = CRYPT_INTEGER_BLOB { cbData: cb_data, pbData: input_bytes.as_ptr().cast_mut() };
    let mut output = CRYPT_INTEGER_BLOB::default();
    let ok = unsafe {
        if protect {
            CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        }
    };
    if ok == 0 {
        let os_err = std::io::Error::last_os_error();
        return Err(ApiError::SessionStorage(format!(
            "DPAPI {} failed: {os_err}",
            if protect { "protect" } else { "unprotect" }
        )));
    }
    if output.pbData.is_null() {
        return Err(ApiError::SessionStorage("DPAPI returned null buffer".into()));
    }
    unsafe {
        let slice = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let result = Zeroizing::new(slice.to_vec());
        slice.zeroize();
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct Sample {
        token: String,
    }

    #[test]
    fn keyed_envelope_encrypts_and_authenticates_payload() {
        let store = InMemoryKeyStore::random();
        let sample = Sample { token: "super-secret-token-value".into() };
        let raw = encode_protected_with(&sample, Some(&store)).unwrap();
        let text = String::from_utf8(raw.clone()).unwrap();
        assert!(!text.contains("super-secret-token-value"), "plaintext leaked: {text}");
        assert!(text.contains("keyed_v1"));

        let decoded: Sample = decode_protected_with(raw.clone(), Some(&store)).unwrap();
        assert_eq!(decoded, sample);

        let wrong = InMemoryKeyStore::random();
        assert!(decode_protected_with::<Sample>(raw, Some(&wrong)).is_err());
    }

    /// What the versions before the key stores wrote, made here without the code under test.
    #[cfg(windows)]
    #[test]
    fn an_envelope_of_an_older_version_is_still_read() {
        let plain = br#"{"token":"from-before"}"#;
        let input = CRYPT_INTEGER_BLOB { cbData: plain.len() as u32, pbData: plain.as_ptr().cast_mut() };
        let mut output = CRYPT_INTEGER_BLOB::default();
        let sealed = unsafe {
            let flags = CRYPTPROTECT_UI_FORBIDDEN;
            assert_ne!(CryptProtectData(&input, null(), null(), null(), null(), flags, &mut output), 0);
            let sealed = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(output.pbData.cast());
            sealed
        };
        let old = format!(r#"{{"dpapi_v1":"{}"}}"#, STANDARD.encode(sealed));
        assert_eq!(decode_protected::<Sample>(old.into_bytes()).unwrap().token, "from-before");
    }

    #[test]
    fn unavailable_store_refuses_to_write_plaintext() {
        let missing = UnavailableKeyStore("no secret service".into());
        let sample = Sample { token: "secret".into() };
        let err = encode_protected_with(&sample, Some(&missing)).unwrap_err();
        assert!(matches!(err, ApiError::NoSecureStorage(_)));
    }

    #[test]
    fn stored_key_round_trips_base64_and_raw() {
        let (key, encoded) = generate_key().unwrap();
        assert_eq!(decode_stored_key(encoded.as_bytes()).unwrap(), key);
        assert_eq!(decode_stored_key(&key).unwrap(), key);
        assert!(decode_stored_key(b"short").is_err());
    }
}
