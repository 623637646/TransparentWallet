use crate::managers::{
    app_mode::{self, AppMode},
    db::{Repository, RepositoryError, ResetSubscription},
};
use rx_rust::{
    observer::Observer,
    subject::{SubjectExt, SubjectObservable, behavior_subject::BehaviorSubject},
    thread_mode::Shared,
};
use std::convert::Infallible;

/// What [`AppModeManager::app_mode`] returns: the app mode subject's observable side only, so a
/// consumer cannot push a mode in and bypass [`AppModeManager::set_app_mode`], which persists it.
pub type AppModeObservable =
    SubjectObservable<BehaviorSubject<'static, AppMode, Infallible, Shared>>;

/// Persists and broadcasts the current [`AppMode`].
///
/// ```no_run
/// # use rust_wallet::{app::WalletApp, managers::app_mode::entities::AppMode};
/// # use rx_rust::observable::ObservableExt;
/// # async fn example(app: &WalletApp) -> Result<(), rust_wallet::error::WalletError> {
/// let _sub = app
///     .app_mode_manager
///     .app_mode()
///     .subscribe_with_callback(|mode| println!("mode = {mode:?}"), |_| {});
///
/// app.app_mode_manager.set_app_mode(AppMode::HotWallet).await?;
/// # Ok(()) }
/// ```
pub struct AppModeManager<R> {
    repository: R,
    app_mode: BehaviorSubject<'static, AppMode, Infallible, Shared>,
    _subscription: ResetSubscription,
}

impl<R> AppModeManager<R>
where
    R: Repository,
{
    pub(crate) async fn new(repository: R) -> Result<Self, RepositoryError> {
        let model = repository.read_unique::<app_mode::Entity>().await?;
        let app_mode = BehaviorSubject::shared(model.app_mode);
        let _subscription = repository.reset_default_when_reset_notify(app_mode.clone());
        Ok(Self {
            repository,
            app_mode,
            _subscription,
        })
    }

    /// Current mode; replays the latest value to new subscribers.
    pub fn app_mode(&self) -> AppModeObservable {
        self.app_mode.clone().into_observable()
    }

    /// Persists `app_mode` and emits it on [`app_mode`](Self::app_mode).
    pub async fn set_app_mode(&self, app_mode: AppMode) -> Result<(), RepositoryError> {
        let mut model = app_mode::Model::default();
        model.app_mode = app_mode.clone();
        self.repository
            .write_unique::<app_mode::Entity>(model)
            .await?;
        log::info!("App mode set to {app_mode:?}");
        let _ = self.app_mode.clone().on_next(app_mode);
        Ok(())
    }
}
