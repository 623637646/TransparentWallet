use rx_rust::{
    disposable::dispose_on_drop::DisposeOnDrop,
    observable::{ObservableExt, ObservableTypes},
    observer::Observer,
    subject::publish_subject::PublishSubject,
    subject::{SubjectExt, SubjectObservable},
    thread_mode::Shared,
};
use sea_orm::{
    ActiveModelTrait, ConnectOptions, Database, DatabaseConnection, EntityTrait, IntoActiveModel,
    PrimaryKeyTrait,
};
use std::{
    convert::Infallible,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    sync::Arc,
};
use thiserror::Error;
use tokio::sync::RwLock;

/// Errors from the SQLite repository.
#[derive(Error, Debug)]
pub enum RepositoryError {
    #[error("Database error: {0}")]
    DBError(#[from] sea_orm::DbErr),

    #[error("IO error: {0}")]
    IOError(#[from] std::io::Error),

    #[error("Working path is not valid UTF-8: {0}")]
    InvalidWorkingPath(PathBuf),
}

/// What [`Repository::reset_notify`] returns: the reset subject's observable side only.
pub type ResetNotify = SubjectObservable<PublishSubject<'static, (), Infallible, Shared>>;

/// A subscription to [`ResetNotify`], which disposes itself when dropped.
///
/// It is spelled through [`ResetNotify`] rather than written out, because a disposal never
/// mentions the observer it was subscribed with: it is the subject's own, so naming it costs
/// nothing and follows the subject if it ever changes.
pub type ResetSubscription = DisposeOnDrop<<ResetNotify as ObservableTypes>::Disposal>;

/// Persistence abstraction used by the managers.
///
/// Every managed table holds exactly one row (`id = 0`), hence the
/// `*_unique` helpers. `reset` wipes everything and emits on `reset_notify`.
pub trait Repository {
    /// Reads the single row of `T`, or `T::Model::default()` if absent.
    fn read_unique<T>(
        &self,
    ) -> impl Future<Output = Result<T::Model, RepositoryError>> + Send + 'static
    where
        T: EntityTrait,
        T::Model: IntoActiveModel<T::ActiveModel> + Default,
        T::ActiveModel: Send,
        <T::PrimaryKey as PrimaryKeyTrait>::ValueType: From<u8>;

    /// Upserts the single row of `T`.
    fn write_unique<T>(
        &self,
        model: T::Model,
    ) -> impl Future<Output = Result<(), RepositoryError>> + Send + 'static
    where
        T: EntityTrait,
        T::Model: IntoActiveModel<T::ActiveModel>,
        T::ActiveModel: Send;

    /// Deletes all data and re-creates the schema.
    fn reset(&self) -> impl Future<Output = Result<(), RepositoryError>> + Send + 'static;

    /// Emits `()` after every successful [`reset`](Self::reset).
    fn reset_notify(&self) -> ResetNotify;

    /// Convenience: push `T::default()` into `target` whenever a reset happens.
    /// Managers use it to reset their `BehaviorSubject`s.

    fn reset_default_when_reset_notify<T>(
        &self,
        mut target: impl Observer<T, Infallible> + Send + 'static,
    ) -> ResetSubscription
    where
        T: Default + Send + 'static,
    {
        self.reset_notify().subscribe_with_callback(
            move |_| {
                let _ = target.on_next(T::default());
            },
            |_| {},
        )
    }
}

/// SQLite-backed [`Repository`]. Cheap to clone (shared connection).
#[derive(Clone)]
pub struct DBManager {
    connection: Arc<RwLock<DatabaseConnection>>,
    working_path: Option<PathBuf>,
    reset_notify: PublishSubject<'static, (), Infallible, Shared>,
}

const DB_NAME: &str = "wallet.db";

impl DBManager {
    /// Opens (or creates) `<working_path>/wallet.db` and syncs the schema.
    pub(crate) async fn new(working_path: PathBuf) -> Result<Self, RepositoryError> {
        let connection = DBManager::connect_db(Some(&working_path)).await?;
        Ok(Self {
            connection: Arc::new(RwLock::new(connection)),
            working_path: Some(working_path),
            reset_notify: PublishSubject::shared(),
        })
    }

    async fn connect_db(
        working_path: Option<&Path>,
    ) -> Result<DatabaseConnection, RepositoryError> {
        // Create working folder if it doesn't exist
        let db_url = if let Some(working_path) = working_path {
            // `create_dir_all` rather than `create_dir`: it is idempotent and also creates the
            // parents, so a nested working directory does not fail here.
            std::fs::create_dir_all(working_path)?;

            let db_path = working_path.join(DB_NAME);
            // Reported rather than asserted: the path comes from the platform through the FFI
            // bridge, and a SQLite URL cannot carry one that is not UTF-8.
            let db_path = db_path
                .to_str()
                .ok_or_else(|| RepositoryError::InvalidWorkingPath(db_path.clone()))?;
            format!("sqlite://{db_path}?mode=rwc")
        } else {
            "sqlite::memory:".to_owned()
        };

        let mut opt = ConnectOptions::new(db_url);
        opt.sqlx_logging(false);

        let connection = Database::connect(opt).await?;
        log::info!("Database connected");

        // Register schema
        connection
            .get_schema_registry(module_path!().split("::").next().unwrap())
            .sync(&connection)
            .await?;

        Ok(connection)
    }

    /// In-memory database for tests.
    #[cfg(test)]
    pub(crate) async fn new_memory_db() -> Result<Self, RepositoryError> {
        let connection = DBManager::connect_db(None).await?;
        Ok(Self {
            connection: Arc::new(RwLock::new(connection)),
            working_path: None,
            reset_notify: PublishSubject::shared(),
        })
    }
}

impl Repository for DBManager {
    fn read_unique<T>(
        &self,
    ) -> impl Future<Output = Result<T::Model, RepositoryError>> + Send + 'static
    where
        T: EntityTrait,
        T::Model: IntoActiveModel<T::ActiveModel> + Default,
        T::ActiveModel: Send,
        <T::PrimaryKey as PrimaryKeyTrait>::ValueType: From<u8>,
    {
        let connection = self.connection.clone();
        async move {
            match T::find_by_id(0)
                .one(connection.read().await.deref())
                .await?
            {
                Some(model) => Ok(model),
                None => Ok(T::Model::default()),
            }
        }
    }

    fn write_unique<T>(
        &self,
        model: T::Model,
    ) -> impl Future<Output = Result<(), RepositoryError>> + Send + 'static
    where
        T: EntityTrait,
        T::Model: IntoActiveModel<T::ActiveModel>,
        T::ActiveModel: Send,
    {
        let connection = self.connection.clone();
        async move {
            let active_model = model.into_active_model();
            let active_model = active_model.reset_all();

            // 1. Try updating the record first (assumes it exists)
            match active_model
                .clone()
                .update(connection.read().await.deref())
                .await
            {
                Ok(_) => Ok(()),
                // 2. If it fails because the row does not exist, insert it
                Err(sea_orm::DbErr::RecordNotUpdated) => {
                    active_model.insert(connection.read().await.deref()).await?;
                    Ok(())
                }
                Err(e) => Err(RepositoryError::DBError(e)),
            }
        }
    }

    fn reset(&self) -> impl Future<Output = Result<(), RepositoryError>> + Send + 'static {
        let connection = self.connection.clone();
        let working_path = self.working_path.clone();
        let mut reset_notify = self.reset_notify.clone();
        async move {
            log::warn!("Reset Database");
            let mut lock = connection.write().await;
            let connection = lock.deref_mut();

            // close db connection
            connection.clone().close().await?;

            // remove db file together with SQLite sidecar files (WAL / journal).
            // Errors here are logged but must not abort the reset: the connection
            // is already closed, so we must always reconnect below to leave the
            // manager in a usable state.
            if let Some(working_path) = &working_path {
                for suffix in ["", "-wal", "-shm", "-journal"] {
                    let path = working_path.join(format!("{DB_NAME}{suffix}"));
                    match tokio::fs::remove_file(&path).await {
                        Ok(()) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(e) => log::error!("Failed to remove {}: {}", path.display(), e),
                    }
                }
            }

            // reconnect
            *connection = DBManager::connect_db(working_path.as_deref()).await?;

            // drop lock
            drop(lock);

            // run reset callbacks
            let _ = reset_notify.on_next(());
            Ok(())
        }
    }

    fn reset_notify(&self) -> ResetNotify {
        self.reset_notify.clone().into_observable()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rx_rust::subject::behavior_subject::BehaviorSubject;

    /// A reset subscription is `Send + Sync`, so it can be stored inside the managers handed to
    /// Dart through `flutter_rust_bridge`, which asks both of them; and dropping it stops the
    /// resets, since it disposes what it wraps.
    #[tokio::test]
    async fn reset_subscription_is_send_sync_and_stops_resetting_on_drop() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<ResetSubscription>();

        let db = DBManager::new_memory_db().await.unwrap();
        let target: BehaviorSubject<'static, u8, Infallible, Shared> = BehaviorSubject::shared(7);
        let subscription = db.reset_default_when_reset_notify(target.clone());

        // While it is held, a reset puts the target back to its default.
        db.reset().await.unwrap();
        assert_eq!(target.value(), 0);

        // Once it is dropped, a reset no longer reaches the target.
        let _ = target.clone().on_next(9);
        drop(subscription);
        db.reset().await.unwrap();
        assert_eq!(target.value(), 9);
    }

    use crate::managers::app_mode::{self, AppMode};
    use std::sync::{Arc as StdArc, Mutex};

    fn cold_model() -> app_mode::Model {
        let mut model = app_mode::Model::default();
        model.app_mode = AppMode::ColdWallet;
        model
    }

    fn hot_model() -> app_mode::Model {
        let mut model = app_mode::Model::default();
        model.app_mode = AppMode::HotWallet;
        model
    }

    fn temp_working_dir() -> PathBuf {
        let unique = format!(
            "janus_wallet_db_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        std::env::temp_dir().join(unique)
    }

    #[tokio::test]
    async fn write_unique_then_read_unique_round_trips() {
        let db = DBManager::new_memory_db().await.unwrap();

        let model = cold_model();
        db.write_unique::<app_mode::Entity>(model.clone())
            .await
            .unwrap();

        let read = db.read_unique::<app_mode::Entity>().await.unwrap();
        assert_eq!(read, model);

        // Second write must update, not insert a duplicate row.
        let model = hot_model();
        db.write_unique::<app_mode::Entity>(model.clone())
            .await
            .unwrap();
        let read = db.read_unique::<app_mode::Entity>().await.unwrap();
        assert_eq!(read, model);
    }

    #[tokio::test]
    async fn reset_wipes_file_db_and_notifies() {
        let dir = temp_working_dir();
        let db = DBManager::new(dir.clone()).await.unwrap();

        let received = StdArc::new(Mutex::new(0usize));
        let received_cloned = received.clone();
        let _sub = db
            .reset_notify()
            .subscribe_with_callback(move |_| *received_cloned.lock().unwrap() += 1, |_| {});

        db.write_unique::<app_mode::Entity>(cold_model())
            .await
            .unwrap();

        db.reset().await.unwrap();

        assert_eq!(*received.lock().unwrap(), 1);
        let read = db.read_unique::<app_mode::Entity>().await.unwrap();
        assert_eq!(read.app_mode, AppMode::Init);

        // The manager must still be usable after a reset (connection re-opened).
        db.write_unique::<app_mode::Entity>(hot_model())
            .await
            .unwrap();

        // Resetting twice in a row must not fail even if sidecar files are absent.
        db.reset().await.unwrap();
        assert_eq!(*received.lock().unwrap(), 2);

        let _ = std::fs::remove_dir_all(dir);
    }
}
