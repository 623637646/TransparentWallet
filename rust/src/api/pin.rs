use crate::api::context::Context;
use crate::utils::bridge_helper::{bridge_state_stream, BridgeSubscription};
use crate::utils::never::BridgeNever;
use flutter_rust_bridge::{frb, DartFnFuture};
pub use rust_wallet::managers::pin::manager::PinAttemptResult;
use zeroize::Zeroizing;

/// Mirror of `rust_wallet`'s `PinAttemptResult` for Dart
/// (`PinAttemptResult_Success` / `PinAttemptResult_Failed`).
#[frb(mirror(PinAttemptResult))]
pub enum _PinAttemptResult {
    Success,
    /// Remaining attempts; `0` means the app has been reset.
    Failed(u8),
}

// PINs arrive as owned `Vec<u8>`, not `&[u8]`: the bridge decodes each argument into a buffer
// of its own, and taking it by value is the only way to wrap that buffer in `Zeroizing` so it is
// wiped once the call ends. The bridge's own transfer buffer is out of reach either way.
impl Context {
    /// Streams whether a PIN is set, replaying the latest value.
    pub async fn has_pin_stream(
        &self,
        on_next: impl Fn(bool) -> DartFnFuture<()> + Send + 'static,
        on_termination: impl FnOnce(Option<BridgeNever>) -> DartFnFuture<()> + Send + 'static,
    ) -> BridgeSubscription {
        bridge_state_stream(
            self.wallet_app.pin_manager.has_pin(),
            on_next,
            on_termination,
        )
    }

    /// Sets the initial PIN. `pin` is the raw digit list (e.g. `[1,2,3,4,5,6]`).
    /// Throws if a PIN already exists.
    ///
    /// ```dart
    /// await ref.appContext.createPin(pin: [1, 2, 3, 4, 5, 6]);
    /// ```
    pub async fn create_pin(&self, pin: Vec<u8>) -> anyhow::Result<()> {
        let pin = Zeroizing::new(pin);
        self.wallet_app.pin_manager.create(&pin).await?;
        Ok(())
    }

    /// Removes the PIN. Throws if none is set.
    pub async fn delete_pin(&self) -> anyhow::Result<()> {
        self.wallet_app.pin_manager.delete_pin().await?;
        Ok(())
    }

    /// Replaces the PIN; a wrong `old_pin` counts as a failed attempt.
    pub async fn update_pin(
        &self,
        old_pin: Vec<u8>,
        new_pin: Vec<u8>,
    ) -> anyhow::Result<PinAttemptResult> {
        let old_pin = Zeroizing::new(old_pin);
        let new_pin = Zeroizing::new(new_pin);
        Ok(self
            .wallet_app
            .pin_manager
            .update_pin(&old_pin, &new_pin)
            .await?)
    }

    /// Checks the PIN.
    ///
    /// ```dart
    /// final result = await ref.appContext.verifyPin(pin: digits);
    /// switch (result) {
    ///   case PinAttemptResult_Success():
    ///     // unlocked
    ///   case PinAttemptResult_Failed(:final field0):
    ///     // field0 == remaining attempts; 0 => app was reset
    /// }
    /// ```
    pub async fn verify_pin(&self, pin: Vec<u8>) -> anyhow::Result<PinAttemptResult> {
        let pin = Zeroizing::new(pin);
        Ok(self.wallet_app.pin_manager.verify_pin(&pin).await?)
    }
}
