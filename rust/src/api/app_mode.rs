use crate::api::context::Context;
use crate::utils::bridge_helper::{bridge_state_stream, BridgeSubscription};
use crate::utils::never::BridgeNever;
use flutter_rust_bridge::{frb, DartFnFuture};
pub use rust_wallet::managers::app_mode::entities::AppMode;

/// Mirror of `rust_wallet`'s `AppMode` for Dart.
#[frb(mirror(AppMode))]
pub enum _AppMode {
    Init,
    ColdWallet,
    HotWallet,
}

impl Context {
    /// Streams the current [`AppMode`], replaying the latest value.
    ///
    /// ```dart
    /// RustStreamBuilder<AppMode, BridgeNever>(
    ///   subscriptionBuilder: (ctx, onNext, onTermination) =>
    ///       ctx.appModeStream(onNext: onNext, onTermination: onTermination),
    ///   builder: (context, mode) => Text('$mode'),
    /// )
    /// ```
    pub async fn app_mode_stream(
        &self,
        on_next: impl Fn(AppMode) -> DartFnFuture<()> + Send + 'static,
        on_termination: impl FnOnce(Option<BridgeNever>) -> DartFnFuture<()> + Send + 'static,
    ) -> BridgeSubscription {
        bridge_state_stream(
            self.wallet_app.app_mode_manager.app_mode(),
            on_next,
            on_termination,
        )
    }

    /// Persists the chosen mode.
    ///
    /// ```dart
    /// await ref.appContext.setAppMode(appMode: AppMode.coldWallet);
    /// ```
    pub async fn set_app_mode(&self, app_mode: AppMode) -> anyhow::Result<()> {
        self.wallet_app
            .app_mode_manager
            .set_app_mode(app_mode)
            .await?;
        Ok(())
    }
}
