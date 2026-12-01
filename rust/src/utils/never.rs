use flutter_rust_bridge::frb;
use std::convert::Infallible;

/// Error type for streams that can never fail. FRB cannot mirror
/// [`Infallible`] yet, so this opaque wrapper stands in; Dart only ever sees
/// `null` for it.
///
/// TODO: replace with `Infallible` once
/// <https://github.com/fzyzcjy/flutter_rust_bridge/issues/2920> is fixed.
#[frb(opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BridgeNever(Infallible);

impl From<Infallible> for BridgeNever {
    fn from(never: Infallible) -> Self {
        match never {}
    }
}
