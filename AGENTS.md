# Janus Wallet

An air-gapped crypto wallet. One install runs in exactly one mode: **Cold** (fully offline; holds the keys and signs) or **Hot** (online; reads balances, builds and broadcasts transactions). The two instances talk only through QR codes, so private keys never leave the cold device. Product overview: [README.md](README.md).

## Ground rules

- **The app is in development.** Choose the best design every time, whatever it costs to change: rewrite schemas, APIs and stored formats freely, with no backward compatibility, migrations or deprecation paths.
- **`flutter_secure_storage` is trusted as fully secure.** Store secrets in it directly; it needs no extra protection layered on top.

## Architecture

`lib` (Dart) → `rust` → `rust_wallet` → `rust_secret`. Each layer depends only on the layers to its right.

- **`lib/`**: Flutter UI. Business logic and state live in Rust; Dart renders the streams Rust exposes.
- **`rust/`**: the flutter_rust_bridge layer. Methods in `rust/src/api/` stay thin and delegate to `WalletApp` in `rust_wallet`. Expose Rust state to Dart through [bridge_helper.rs](rust/src/utils/bridge_helper.rs): `bridge_state_stream` for a current value, `bridge_event_stream` when every value counts.
- **`rust_wallet/`**: all business logic: the managers in `src/managers/`, SQLite through sea-orm, localization, rx-rust observables.
- **`rust_secret/`**: pure cryptography (PIN key derivation, encryption, key pairs). It has no I/O and no knowledge of the wallet, and zeroizes every secret once used.

## Code generation

`lib/src/rust/` and `rust/src/frb_generated.rs` are generated. After changing anything under `rust/src/api/`, regenerate from the repo root:

```sh
flutter_rust_bridge_codegen generate
```

## UI

- Take every visual parameter (colors, spacing, radius, typography) from [design_tokens.dart](lib/src/utils/design_tokens.dart), following [DESIGN.md](DESIGN.md). When the design needs a value the tokens lack, add or change the token there.
- Subscribe to Rust streams with [RustStreamBuilder](lib/src/widgets/common/rust_stream_builder.dart).
- Render user-visible text with [LocalizedText](lib/src/widgets/common/localized_text.dart), keyed by a Fluent message id. The strings live on the Rust side, in `rust_wallet/locales/<lang>/main.ftl`: add, change and delete each id in every locale together, and delete ids the code no longer uses.
- Put widgets reused across screens in `lib/src/widgets/common/`.

## Logging

Log critical business paths and every error-handling branch: Dart through `logger` in [logger.dart](lib/src/utils/logger.dart), Rust through the `log` crate (forwarded to Dart over the bridge). Keep PINs, keys and other secrets out of log messages.

## Before finishing

Every check below passes for each area you touched:

- **Dart**: `dart format` on changed files, then `flutter analyze`. There is no Dart test suite yet.
- **Rust**: in each changed crate, `cargo fmt` and `cargo test`. A change can break the crates to its left, so run `cargo test` in those too.
