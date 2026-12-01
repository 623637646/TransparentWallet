import 'dart:io';

import 'package:janus_wallet/src/rust/api/context.dart';
import 'package:logger/logger.dart';

/// App-wide logger. Prints only in debug builds (default `DevelopmentFilter`).
///
/// ```dart
/// logger.i('App context initialized');
/// logger.e('Reset failed', error: error, stackTrace: stackTrace);
/// ```
final Logger logger = Logger(
  printer: PrettyPrinter(
    methodCount: 0,
    errorMethodCount: 8,
    lineLength: 120,
    // Disabled on iOS: https://github.com/flutter/flutter/issues/20663
    colors: !Platform.isIOS,
    printEmojis: true,
    dateTimeFormat: DateTimeFormat.onlyTimeAndSinceStart,
  ),
);

/// Sink for Rust log records; passed as `logger:` to `initContext`.
void logFromRust(LogEntry logEntry) {
  final message = '[${logEntry.tag}] ${logEntry.msg}';
  final time = DateTime.fromMillisecondsSinceEpoch(
    logEntry.timeMillis.toInt(),
    isUtc: true,
  ).toLocal();

  switch (logEntry.level) {
    case LogLevel.trace:
      logger.t(message, time: time);
      break;
    case LogLevel.debug:
      logger.d(message, time: time);
      break;
    case LogLevel.info:
      logger.i(message, time: time);
      break;
    case LogLevel.warn:
      logger.w(message, time: time);
      break;
    case LogLevel.error:
      logger.e(message, time: time);
      break;
  }
}
