use crate::{
    error::WalletError,
    managers::{
        db::{Repository, ResetSubscription},
        pin,
        secure_storage::{SecureStorage, SecureStorageError},
    },
};
use rust_secret::secret_context::SecretContext;
use rx_rust::{
    disposable::dispose_on_drop::DisposeOnDrop,
    observable::{ObservableExt, ObservableTypes},
    observer::Observer,
    operators::transforming::map::Map,
    subject::{
        SubjectExt, SubjectObservable, behavior_subject::BehaviorSubject,
        publish_subject::PublishSubject,
    },
    thread_mode::Shared,
};
use std::convert::Infallible;
use thiserror::Error;
use zeroize::Zeroizing;

/// State-machine violations (e.g. verifying before a PIN exists).
#[derive(Error, Debug)]
pub enum PinError {
    #[error("Create pin when has pin")]
    CreatePinWhenHasPin,

    #[error("Delete pin when no pin")]
    DeletePinWhenNoPin,

    #[error("Update pin when no pin")]
    UpdatePinWhenNoPin,

    #[error("Verify pin when no pin")]
    VerifyPinWhenNoPin,

    #[error("Stored PIN data could not be read")]
    CorruptedSecretContext,
}

/// Outcome of a PIN check.
pub enum PinAttemptResult {
    Success,
    /// Wrong PIN; carries the remaining attempts. `0` means the limit was
    /// hit and a full app reset has been triggered.
    Failed(u8),
}

/// What [`PinManager::app_reset_required`] returns: the reset subject's observable side only.
pub(crate) type AppResetRequired =
    SubjectObservable<PublishSubject<'static, (), Infallible, Shared>>;

/// A subscription to [`AppResetRequired`], which disposes itself when dropped.
pub(crate) type AppResetSubscription =
    DisposeOnDrop<<AppResetRequired as ObservableTypes>::Disposal>;

/// The secret context, `None` until the user sets a PIN.
type SecretContextSubject = BehaviorSubject<'static, Option<SecretContext>, Infallible, Shared>;

/// What [`PinManager::has_pin`] returns: whether a PIN is set.
///
/// Named rather than boxed: its selector captures nothing, so it is a plain function pointer and
/// the whole pipeline can be written out. The source is the subject's observable side only, so a
/// consumer cannot push a secret context in through it.
pub type HasPin = Map<
    Option<SecretContext>,
    SubjectObservable<SecretContextSubject>,
    fn(Option<SecretContext>) -> bool,
>;

const KEY_NAME_DEVICE_SECRET: &str = "hardware_based_device_secret";
const KEY_NAME_NUMBER_OF_PIN_FAILED: &str = "number_of_pin_failed";

/// How many failed PIN attempts in a row trigger a full app reset.
const TOTAL_ATTEMPTS: u8 = 3;

/// Creates, verifies and rotates the user's PIN.
///
/// The PIN never touches disk: it locks a [`SecretContext`] stored in the
/// database, mixed with a random device secret held in secure storage.
/// After `TOTAL_ATTEMPTS` (3) consecutive failures an app reset is requested.
///
/// ```no_run
/// # use rust_wallet::{app::WalletApp, managers::pin::manager::PinAttemptResult};
/// # async fn example(app: &WalletApp) -> Result<(), rust_wallet::error::WalletError> {
/// let pin = &app.pin_manager;
/// pin.create(b"123456").await?;
///
/// match pin.verify_pin(b"000000").await? {
///     PinAttemptResult::Success => println!("unlocked"),
///     PinAttemptResult::Failed(left) => println!("{left} attempts left"),
/// }
///
/// pin.update_pin(b"123456", b"654321").await?;
/// # Ok(()) }
/// ```
pub struct PinManager<R, S> {
    repository: R,
    secure_storage: S,
    // None means that the user has not set a PIN yet.
    secret_context: SecretContextSubject,
    app_reset_required: PublishSubject<'static, (), Infallible, Shared>,
    _subscription: ResetSubscription,
}

impl<R, S> PinManager<R, S>
where
    R: Repository,
    S: SecureStorage,
{
    pub(crate) async fn new(repository: R, secure_storage: S) -> Result<Self, WalletError> {
        let model = repository.read_unique::<pin::Entity>().await?;
        // Reported rather than asserted: stored data that cannot be read would otherwise panic on
        // every start, with no way out of it, and silently treating it as "no PIN set" would drop
        // the PIN protection altogether.
        let secret_context = match model.secret_context_data {
            Some(value) => Some(SecretContext::from_bytes(&value).ok_or_else(|| {
                log::error!("Stored PIN data could not be read");
                PinError::CorruptedSecretContext
            })?),
            None => None,
        };
        let secret_context = BehaviorSubject::shared(secret_context);
        let _subscription = repository.reset_default_when_reset_notify(secret_context.clone());
        Ok(Self {
            repository,
            secure_storage,
            secret_context,
            app_reset_required: PublishSubject::shared(),
            _subscription,
        })
    }

    /// Returns the device secret, generating and storing one on first use.
    ///
    /// Zeroized on drop, so it is wiped on every path out of the caller, early returns and
    /// panics included. Callers keep it in a block that ends right after use.
    async fn device_secret(&self) -> Result<Zeroizing<Vec<u8>>, SecureStorageError> {
        if let Some(device_secret) = self
            .secure_storage
            .read(KEY_NAME_DEVICE_SECRET.to_owned())
            .await?
        {
            return Ok(Zeroizing::new(device_secret));
        }
        let device_secret = Zeroizing::new(SecretContext::generate_device_secret().to_vec());
        // The copy handed to secure storage crosses the bridge to the host, which owns it from
        // then on, so it cannot be zeroized here. Every copy Rust keeps is.
        self.secure_storage
            .write(
                KEY_NAME_DEVICE_SECRET.to_owned(),
                Some(device_secret.to_vec()),
            )
            .await?;
        Ok(device_secret)
    }

    async fn remove_device_secret(&self) -> Result<(), SecureStorageError> {
        self.secure_storage
            .write(KEY_NAME_DEVICE_SECRET.to_owned(), None)
            .await
    }

    /// Counts one failed attempt and reports how many are left, asking for a full app reset once
    /// there are none.
    async fn handle_pin_failed(&self) -> Result<u8, SecureStorageError> {
        let failed = self
            .secure_storage
            .read(KEY_NAME_NUMBER_OF_PIN_FAILED.to_owned())
            .await?
            .and_then(|mut data| data.pop())
            .unwrap_or(0);
        // Saturating and capped: a stored count at the maximum of its type would otherwise wrap
        // back to zero and hand out a fresh set of attempts.
        let failed = failed.saturating_add(1).min(TOTAL_ATTEMPTS);
        // Persisted before the reset is asked for, not after: if the reset fails or the app dies
        // first, the count is already at the limit, so the next attempt asks again instead of
        // letting the PIN be guessed three more times.
        self.secure_storage
            .write(KEY_NAME_NUMBER_OF_PIN_FAILED.to_owned(), Some(vec![failed]))
            .await?;
        let remaining = TOTAL_ATTEMPTS - failed;
        if remaining == 0 {
            log::warn!("PIN attempts exhausted, asking for a full app reset");
            let _ = self.app_reset_required.clone().on_next(());
        } else {
            log::info!("PIN attempt failed, {} attempt(s) left", remaining);
        }
        Ok(remaining)
    }

    async fn reset_pin_failed_count(&self) -> Result<(), SecureStorageError> {
        self.secure_storage
            .write(KEY_NAME_NUMBER_OF_PIN_FAILED.to_owned(), Some(vec![0]))
            .await
    }

    /// Emits once per PIN exhaustion; [`crate::app::WalletApp`] reacts by
    /// wiping all data.
    pub(crate) fn app_reset_required(&self) -> AppResetRequired {
        self.app_reset_required.clone().into_observable()
    }

    /// Whether a PIN is set; replays the latest value.
    ///
    /// Derived from the secret context rather than kept beside it, so it cannot miss a way the
    /// context changes.
    pub fn has_pin(&self) -> HasPin {
        self.secret_context
            .clone()
            .into_observable()
            .map(is_pin_set as fn(_) -> _)
    }

    /// Sets the initial PIN. Errors with [`PinError::CreatePinWhenHasPin`]
    /// if one exists.
    pub async fn create(&self, pin: &[u8]) -> Result<(), WalletError> {
        if self.secret_context.value().is_some() {
            return Err(PinError::CreatePinWhenHasPin.into());
        }
        let secret_context = {
            let device_secret = self.device_secret().await?;
            SecretContext::new(pin, &device_secret)
        };

        let mut model = pin::Model::default();
        model.secret_context_data = Some(secret_context.to_bytes());
        self.repository.write_unique::<pin::Entity>(model).await?;
        let _ = self.secret_context.clone().on_next(Some(secret_context));
        log::info!("PIN created");
        Ok(())
    }

    /// Removes the PIN, the device secret and the failure counter.
    pub async fn delete_pin(&self) -> Result<(), WalletError> {
        if self.secret_context.value().is_none() {
            return Err(PinError::DeletePinWhenNoPin.into());
        }
        self.reset_pin_failed_count().await?;
        self.remove_device_secret().await?;

        let mut model = pin::Model::default();
        model.secret_context_data = None;
        self.repository.write_unique::<pin::Entity>(model).await?;
        let _ = self.secret_context.clone().on_next(None);
        log::info!("PIN deleted");
        Ok(())
    }

    /// Replaces the PIN. A wrong `old_pin` counts as a failed attempt.
    pub async fn update_pin(
        &self,
        old_pin: &[u8],
        new_pin: &[u8],
    ) -> Result<PinAttemptResult, WalletError> {
        let Some(mut secret_context) = self.secret_context.value() else {
            return Err(PinError::UpdatePinWhenNoPin.into());
        };
        let updated = {
            let device_secret = self.device_secret().await?;
            secret_context.update_pin(old_pin, new_pin, &device_secret)
        };
        if !updated {
            let remaining_attempts = self.handle_pin_failed().await?;
            return Ok(PinAttemptResult::Failed(remaining_attempts));
        }
        self.reset_pin_failed_count().await?;

        let mut model = pin::Model::default();
        model.secret_context_data = Some(secret_context.to_bytes());
        self.repository.write_unique::<pin::Entity>(model).await?;
        let _ = self.secret_context.clone().on_next(Some(secret_context));
        log::info!("PIN updated");
        Ok(PinAttemptResult::Success)
    }

    /// Checks `pin`; success resets the failure counter.
    pub async fn verify_pin(&self, pin: &[u8]) -> Result<PinAttemptResult, WalletError> {
        let Some(secret_context) = self.secret_context.value() else {
            return Err(PinError::VerifyPinWhenNoPin.into());
        };
        let verified = {
            let device_secret = self.device_secret().await?;
            secret_context.verify_pin(pin, &device_secret)
        };
        if verified {
            self.reset_pin_failed_count().await?;
            Ok(PinAttemptResult::Success)
        } else {
            let remaining_attempts = self.handle_pin_failed().await?;
            Ok(PinAttemptResult::Failed(remaining_attempts))
        }
    }
}

/// The selector of [`HasPin`].
fn is_pin_set(secret_context: Option<SecretContext>) -> bool {
    secret_context.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::managers::{
        db::DBManager,
        secure_storage::{SecureStorageError, mock_secure_storage::MockSecureStorage},
    };

    use std::sync::{Arc, Mutex};

    const PIN: &[u8] = b"123456";
    const NEW_PIN: &[u8] = b"654321";
    const WRONG_PIN: &[u8] = b"111111";

    #[tokio::test]
    async fn new_manager_starts_without_pin() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db, secure_storage).await.unwrap();

        assert!(manager.secret_context.value().is_none());
        assert!(matches!(
            manager.verify_pin(PIN).await,
            Err(WalletError::PinError(PinError::VerifyPinWhenNoPin))
        ));
    }

    /// `has_pin` is derived from the secret context rather than set beside it, so this covers
    /// every way the context changes: loaded at startup, a PIN created, a PIN deleted, and a full
    /// app reset, which clears the context from the repository's side.
    #[tokio::test]
    async fn has_pin_follows_the_secret_context() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db.clone(), secure_storage).await.unwrap();

        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_in_observer = seen.clone();
        let _subscription = manager.has_pin().subscribe_with_callback(
            move |has_pin| seen_in_observer.lock().unwrap().push(has_pin),
            |_| {},
        );

        // Subscribing takes the current value.
        assert_eq!(*seen.lock().unwrap(), [false]);

        manager.create(PIN).await.unwrap();
        assert_eq!(*seen.lock().unwrap(), [false, true]);

        manager.delete_pin().await.unwrap();
        assert_eq!(*seen.lock().unwrap(), [false, true, false]);

        // A reset clears the secret context from the repository's side, which has to reach
        // `has_pin` as well.
        manager.create(PIN).await.unwrap();
        db.reset().await.unwrap();
        assert_eq!(*seen.lock().unwrap(), [false, true, false, true, false]);
    }

    #[tokio::test]
    async fn create_pin_stores_secret_context_and_verifies_pin() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db, secure_storage).await.unwrap();

        manager.create(PIN).await.unwrap();

        assert!(manager.secret_context.value().is_some());
        assert!(matches!(
            manager.verify_pin(PIN).await,
            Ok(PinAttemptResult::Success)
        ));
        assert!(matches!(
            manager.verify_pin(WRONG_PIN).await,
            Ok(PinAttemptResult::Failed(_))
        ));
    }

    #[tokio::test]
    async fn create_pin_fails_when_pin_already_exists() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db, secure_storage).await.unwrap();
        manager.create(PIN).await.unwrap();

        let result = manager.create(NEW_PIN).await;

        assert!(matches!(
            result,
            Err(WalletError::PinError(PinError::CreatePinWhenHasPin))
        ));
        assert!(matches!(
            manager.verify_pin(PIN).await,
            Ok(PinAttemptResult::Success)
        ));
        assert!(matches!(
            manager.verify_pin(NEW_PIN).await,
            Ok(PinAttemptResult::Failed(_))
        ));
    }

    #[tokio::test]
    async fn delete_pin_clears_secret_context() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db, secure_storage).await.unwrap();
        manager.create(PIN).await.unwrap();

        manager.delete_pin().await.unwrap();

        assert!(manager.secret_context.value().is_none());
        assert!(matches!(
            manager.verify_pin(PIN).await,
            Err(WalletError::PinError(PinError::VerifyPinWhenNoPin))
        ));
    }

    #[tokio::test]
    async fn delete_pin_fails_when_pin_does_not_exist() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db, secure_storage).await.unwrap();

        assert!(matches!(
            manager.delete_pin().await,
            Err(WalletError::PinError(PinError::DeletePinWhenNoPin))
        ));
    }

    #[tokio::test]
    async fn update_pin_replaces_old_pin() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db, secure_storage).await.unwrap();
        manager.create(PIN).await.unwrap();

        manager.update_pin(PIN, NEW_PIN).await.unwrap();

        assert!(matches!(
            manager.verify_pin(PIN).await,
            Ok(PinAttemptResult::Failed(_))
        ));
        assert!(matches!(
            manager.verify_pin(NEW_PIN).await,
            Ok(PinAttemptResult::Success)
        ));
    }

    #[tokio::test]
    async fn update_pin_fails_when_old_pin_is_wrong() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db, secure_storage).await.unwrap();
        manager.create(PIN).await.unwrap();

        let result = manager.update_pin(WRONG_PIN, NEW_PIN).await;

        assert!(matches!(result, Ok(PinAttemptResult::Failed(_))));
        assert!(matches!(
            manager.verify_pin(PIN).await,
            Ok(PinAttemptResult::Success)
        ));
        assert!(matches!(
            manager.verify_pin(NEW_PIN).await,
            Ok(PinAttemptResult::Failed(_))
        ));
    }

    #[tokio::test]
    async fn update_pin_fails_when_pin_does_not_exist() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db, secure_storage).await.unwrap();

        assert!(matches!(
            manager.update_pin(PIN, NEW_PIN).await,
            Err(WalletError::PinError(PinError::UpdatePinWhenNoPin))
        ));
    }

    #[tokio::test]
    async fn pin_state_is_loaded_from_repository() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db.clone(), secure_storage.clone())
            .await
            .unwrap();
        manager.create(PIN).await.unwrap();

        let reloaded_manager = PinManager::new(db, secure_storage).await.unwrap();

        assert!(reloaded_manager.secret_context.value().is_some());
        assert!(reloaded_manager.verify_pin(PIN).await.is_ok());
    }

    #[tokio::test]
    async fn create_pin_fails_when_device_secret_cannot_be_persisted() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new_failing(false, true);
        let manager = PinManager::new(db, secure_storage).await.unwrap();

        assert!(matches!(
            manager.create(PIN).await,
            Err(WalletError::SecureStorageError(
                SecureStorageError::WriteFailed(_)
            ))
        ));
        assert!(manager.secret_context.value().is_none());
    }

    #[tokio::test]
    async fn handle_pin_failed_emits_reset_signal_on_exhaustion() {
        use rx_rust::observable::ObservableExt;
        use std::sync::{Arc, Mutex};

        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db, secure_storage).await.unwrap();
        manager.create(PIN).await.unwrap();

        let received: Arc<Mutex<Vec<()>>> = Arc::new(Mutex::new(vec![]));
        let received_clone = received.clone();
        let _sub = manager.app_reset_required().subscribe_with_callback(
            move |_| {
                received_clone.lock().unwrap().push(());
            },
            |_| {},
        );

        // 1st and 2nd wrong attempts — no signal yet
        assert!(matches!(
            manager.verify_pin(WRONG_PIN).await,
            Ok(PinAttemptResult::Failed(2))
        ));
        assert!(matches!(
            manager.verify_pin(WRONG_PIN).await,
            Ok(PinAttemptResult::Failed(1))
        ));
        assert_eq!(received.lock().unwrap().len(), 0);

        // 3rd wrong attempt — signal fires
        assert!(matches!(
            manager.verify_pin(WRONG_PIN).await,
            Ok(PinAttemptResult::Failed(0))
        ));
        assert_eq!(received.lock().unwrap().len(), 1);
    }

    /// The count is persisted before the reset is asked for, so a reset that never happens — it
    /// failed, or the app died first — does not hand out three fresh attempts on the next start.
    #[tokio::test]
    async fn the_exhausted_count_is_persisted_before_the_reset_is_asked_for() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db, secure_storage.clone()).await.unwrap();
        manager.create(PIN).await.unwrap();

        for _ in 0..TOTAL_ATTEMPTS {
            manager.verify_pin(WRONG_PIN).await.unwrap();
        }

        assert_eq!(
            secure_storage
                .read(KEY_NAME_NUMBER_OF_PIN_FAILED.to_owned())
                .await
                .unwrap(),
            Some(vec![TOTAL_ATTEMPTS])
        );

        // Nothing was reset here, so a further attempt asks again instead of granting more.
        assert!(matches!(
            manager.verify_pin(WRONG_PIN).await,
            Ok(PinAttemptResult::Failed(0))
        ));
    }

    /// A stored count at the maximum of its type must not wrap back to zero and restore the
    /// attempts it was meant to have used up.
    #[tokio::test]
    async fn a_count_at_the_type_maximum_does_not_wrap_around() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db, secure_storage.clone()).await.unwrap();
        manager.create(PIN).await.unwrap();

        secure_storage
            .write(
                KEY_NAME_NUMBER_OF_PIN_FAILED.to_owned(),
                Some(vec![u8::MAX]),
            )
            .await
            .unwrap();

        assert!(matches!(
            manager.verify_pin(WRONG_PIN).await,
            Ok(PinAttemptResult::Failed(0))
        ));
        assert_eq!(
            secure_storage
                .read(KEY_NAME_NUMBER_OF_PIN_FAILED.to_owned())
                .await
                .unwrap(),
            Some(vec![TOTAL_ATTEMPTS])
        );
    }

    /// Stored PIN data that cannot be read is reported, not asserted: a panic would happen on
    /// every start, and treating it as "no PIN set" would drop the protection.
    #[tokio::test]
    async fn corrupted_stored_pin_data_is_reported() {
        let db = DBManager::new_memory_db().await.unwrap();
        let mut model = pin::Model::default();
        model.secret_context_data = Some(b"not a secret context".to_vec());
        db.write_unique::<pin::Entity>(model).await.unwrap();

        assert!(matches!(
            PinManager::new(db, MockSecureStorage::new()).await,
            Err(WalletError::PinError(PinError::CorruptedSecretContext))
        ));
    }

    #[tokio::test]
    async fn verify_pin_resets_failed_count_on_success() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db, secure_storage.clone()).await.unwrap();
        manager.create(PIN).await.unwrap();

        // 1st wrong attempt → remaining attempts = 2
        assert!(matches!(
            manager.verify_pin(WRONG_PIN).await,
            Ok(PinAttemptResult::Failed(2))
        ));
        assert_eq!(
            secure_storage
                .read(KEY_NAME_NUMBER_OF_PIN_FAILED.to_owned())
                .await
                .unwrap()
                .unwrap(),
            vec![1]
        );

        // Correct pin → resets count to 0
        assert!(matches!(
            manager.verify_pin(PIN).await,
            Ok(PinAttemptResult::Success)
        ));
        assert_eq!(
            secure_storage
                .read(KEY_NAME_NUMBER_OF_PIN_FAILED.to_owned())
                .await
                .unwrap()
                .unwrap(),
            vec![0]
        );

        // Wrong again → counting restarts from 3
        assert!(matches!(
            manager.verify_pin(WRONG_PIN).await,
            Ok(PinAttemptResult::Failed(2))
        ));
    }

    #[tokio::test]
    async fn update_pin_failures_increment_failed_count_and_success_resets() {
        let db = DBManager::new_memory_db().await.unwrap();
        let secure_storage = MockSecureStorage::new();
        let manager = PinManager::new(db, secure_storage.clone()).await.unwrap();
        manager.create(PIN).await.unwrap();

        // Update with wrong pin → remaining attempts = 2
        assert!(matches!(
            manager.update_pin(WRONG_PIN, NEW_PIN).await,
            Ok(PinAttemptResult::Failed(2))
        ));
        assert_eq!(
            secure_storage
                .read(KEY_NAME_NUMBER_OF_PIN_FAILED.to_owned())
                .await
                .unwrap()
                .unwrap(),
            vec![1]
        );

        // Update with correct old pin → resets count to 0
        manager.update_pin(PIN, NEW_PIN).await.unwrap();
        assert_eq!(
            secure_storage
                .read(KEY_NAME_NUMBER_OF_PIN_FAILED.to_owned())
                .await
                .unwrap()
                .unwrap(),
            vec![0]
        );
    }
}
