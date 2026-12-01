import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:janus_wallet/src/rust/frb_generated.dart';
import 'package:janus_wallet/src/utils/ffi_logging_handler.dart';
import 'package:janus_wallet/src/widgets/my_app.dart';

/// Entry point: loads the Rust library, then starts the Riverpod-scoped app.
Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();

  // Init flutter_rust_bridge
  await RustLib.init(handler: CustomLoggingHandler());

  runApp(const ProviderScope(child: MyApp()));
}
