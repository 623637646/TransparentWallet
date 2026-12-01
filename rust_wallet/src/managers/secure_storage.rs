use futures::future::BoxFuture;
use std::sync::Arc;
use thiserror::Error;

/// Errors reported by the host's secure storage (Keychain / Keystore).
#[derive(Error, Debug)]
pub enum SecureStorageError {
    #[error("Read failed: {0}")]
    ReadFailed(String),

    #[error("Write failed: {0}")]
    WriteFailed(String),

    #[error("Clean failed: {0}")]
    CleanFailed(String),
}

/// Key/value store for small secrets (device secret, PIN failure counter).
///
/// Implemented by [`SecureStorageManager`] in production and by a mock in
/// tests.
pub trait SecureStorage {
    /// Stores `data` under `key`; `None` deletes the key.
    fn write(
        &self,
        key: String,
        data: Option<Vec<u8>>,
    ) -> impl Future<Output = Result<(), SecureStorageError>>;

    /// Returns the value for `key`, or `None` if absent.
    fn read(
        &self,
        key: String,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, SecureStorageError>>;

    /// Deletes every key owned by the app.
    fn clean(&self) -> impl Future<Output = Result<(), SecureStorageError>>;
}

/// Host callback: `(key, Some(data))` writes, `(key, None)` deletes.
pub type SecureStorageWriter = Arc<
    dyn Fn(String, Option<Vec<u8>>) -> BoxFuture<'static, Result<(), SecureStorageError>>
        + Send
        + Sync,
>;

/// Host callback: reads `key`.
pub type SecureStorageReader = Arc<
    dyn Fn(String) -> BoxFuture<'static, Result<Option<Vec<u8>>, SecureStorageError>> + Send + Sync,
>;

/// Host callback: deletes all keys.
pub type SecureStorageCleaner =
    Arc<dyn Fn() -> BoxFuture<'static, Result<(), SecureStorageError>> + Send + Sync>;

/// [`SecureStorage`] that forwards to the host-provided closures.
///
/// ```
/// use rust_wallet::managers::secure_storage::{SecureStorageError, SecureStorageWriter};
/// use std::sync::Arc;
///
/// // A writer that rejects everything; readers/cleaners follow the same shape.
/// let writer: SecureStorageWriter = Arc::new(|key, _data| {
///     Box::pin(async move { Err(SecureStorageError::WriteFailed(format!("{key}: read-only"))) })
/// });
/// ```
#[derive(Clone)]
pub struct SecureStorageManager {
    writer: SecureStorageWriter,
    reader: SecureStorageReader,
    cleaner: SecureStorageCleaner,
}

impl SecureStorageManager {
    pub(crate) fn new(
        writer: SecureStorageWriter,
        reader: SecureStorageReader,
        cleaner: SecureStorageCleaner,
    ) -> Self {
        Self {
            writer,
            reader,
            cleaner,
        }
    }
}

impl SecureStorage for SecureStorageManager {
    async fn write(&self, key: String, data: Option<Vec<u8>>) -> Result<(), SecureStorageError> {
        // Routine traffic, so `debug`: at `warn` every read and write of normal operation drowns
        // out the entries that really are warnings. Only the key is logged, never the value.
        log::debug!("Secure storage write: {key}");
        (self.writer)(key.clone(), data).await.inspect_err(|error| {
            log::error!("Secure storage write failed for {key}: {error}");
        })
    }

    async fn read(&self, key: String) -> Result<Option<Vec<u8>>, SecureStorageError> {
        log::debug!("Secure storage read: {key}");
        (self.reader)(key.clone()).await.inspect_err(|error| {
            log::error!("Secure storage read failed for {key}: {error}");
        })
    }

    async fn clean(&self) -> Result<(), SecureStorageError> {
        log::warn!("Secure storage clean");
        (self.cleaner)().await.inspect_err(|error| {
            log::error!("Secure storage clean failed: {error}");
        })
    }
}

/// In-memory [`SecureStorage`] with optional injected failures, for tests.
#[cfg(test)]
pub(crate) mod mock_secure_storage {
    use super::*;
    use std::{
        collections::HashMap,
        sync::{Arc, RwLock},
    };

    #[derive(Debug, Clone)]
    pub(crate) struct MockSecureStorage {
        data: Arc<RwLock<HashMap<String, Vec<u8>>>>,
        read_failure: bool,
        write_failure: bool,
    }

    impl MockSecureStorage {
        pub(crate) fn new() -> Self {
            Self {
                data: Arc::new(RwLock::new(HashMap::new())),
                read_failure: false,
                write_failure: false,
            }
        }

        pub(crate) fn new_failing(read_failure: bool, write_failure: bool) -> Self {
            Self {
                data: Arc::new(RwLock::new(HashMap::new())),
                read_failure,
                write_failure,
            }
        }
    }

    impl SecureStorage for MockSecureStorage {
        async fn write(
            &self,
            key: String,
            data: Option<Vec<u8>>,
        ) -> Result<(), SecureStorageError> {
            if self.write_failure {
                Err(SecureStorageError::WriteFailed("write denied".to_owned()))
            } else {
                match data {
                    Some(data) => {
                        self.data.write().unwrap().insert(key, data);
                    }
                    None => {
                        self.data.write().unwrap().remove(&key);
                    }
                }
                Ok(())
            }
        }

        async fn read(&self, key: String) -> Result<Option<Vec<u8>>, SecureStorageError> {
            if self.read_failure {
                Err(SecureStorageError::ReadFailed("read denied".to_owned()))
            } else {
                Ok(self.data.read().unwrap().get(&key).cloned())
            }
        }

        async fn clean(&self) -> Result<(), SecureStorageError> {
            self.data.write().unwrap().clear();
            Ok(())
        }
    }
}
