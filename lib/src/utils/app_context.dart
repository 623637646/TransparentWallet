import 'dart:async';
import 'dart:ui';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:janus_wallet/src/rust/api/context.dart';
import 'package:janus_wallet/src/utils/logger.dart';
import 'package:janus_wallet/src/utils/secure_storage.dart';
import 'package:sqflite/sqflite.dart';

/// FutureProvider that asynchronously initializes the application context.
final appContextProvider = FutureProvider<Context>((ref) async {
  final context = await initAppContext();

  // Listen for system language changes for as long as this provider lives.
  // A WidgetsBindingObserver is used instead of overwriting
  // `PlatformDispatcher.instance.onLocaleChanged`, which would silently break
  // Flutter's own locale handling (the binding installs its own callback).
  final observer = _SystemLocaleObserver(context);
  WidgetsBinding.instance.addObserver(observer);
  ref.onDispose(() => WidgetsBinding.instance.removeObserver(observer));

  return context;
});

/// Initializes the application context.
///
/// This function performs the following setup:
/// 1. Retrieves the local database directory path.
/// 2. Initializes the secure storage manager and its read/write/clean closures.
/// 3. Initializes the Rust core `Context` via FFI with the above dependencies.
/// 4. Synchronizes and listens to system language changes for i18n support.
///
/// Returns the initialized [Context] instance.
Future<Context> initAppContext() async {
  try {
    final workingDir = await getDatabasesPath();
    final secureStorageManager = SecureStorageManager();
    final writer = secureStorageManager.writer();
    final reader = secureStorageManager.reader();
    final cleaner = secureStorageManager.cleaner();

  final context = await initContext(
    workingDir: workingDir,
    logger: logFromRust,
    secureStorageWriter: writer,
    secureStorageReader: reader,
    secureStorageCleaner: cleaner,
  );

    // Set initial system languages
    await _updateSystemLanguages(context);

    logger.i('App context initialized (workingDir: $workingDir)');
    return context;
  } catch (error, stackTrace) {
    logger.e(
      'Failed to initialize app context',
      error: error,
      stackTrace: stackTrace,
    );
    rethrow;
  }
}

/// Forwards system locale changes to the Rust context.
class _SystemLocaleObserver with WidgetsBindingObserver {
  final Context _context;

  _SystemLocaleObserver(this._context);

  @override
  void didChangeLocales(List<Locale>? locales) {
    unawaited(_updateSystemLanguages(_context));
  }
}

/// Sends the current system locales to Rust as BCP-47 tags (`en-US`, `zh`).
Future<void> _updateSystemLanguages(Context context) async {
  final systemLocales = PlatformDispatcher.instance.locales;
  final languages = systemLocales.map((locale) {
    if (locale.countryCode != null) {
      return '${locale.languageCode}-${locale.countryCode}';
    } else {
      return locale.languageCode;
    }
  }).toList();
  await context.setSystemLanguages(languages: languages);
}

/// Extension on [WidgetRef] to allow convenient, synchronous access to the initialized [Context].
extension AppContextRef on WidgetRef {
  /// Retrieves the initialized Rust core FFI [Context] synchronously.
  Context get appContext => read(appContextProvider).requireValue;
}
