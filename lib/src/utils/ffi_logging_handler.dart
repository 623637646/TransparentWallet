import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import 'package:janus_wallet/src/rust/utils/bridge_helper.dart';
import 'package:janus_wallet/src/utils/logger.dart';

/// FRB handler that logs every Dart→Rust call: arguments (sensitive ones
/// masked), duration and result/exception. Stream subscriptions are skipped.
///
/// ```dart
/// await RustLib.init(handler: CustomLoggingHandler());
/// ```
class CustomLoggingHandler extends BaseHandler {
  /// Replaces values whose argument name contains a sensitive keyword.
  Map<String, dynamic> _maskArguments(Map<String, dynamic> argMap) {
    const sensitiveKeys = {
      'pin',
      'oldpin',
      'newpin',
      'seed',
      'privatekey',
      'password',
      'secret',
      'key',
    };
    final masked = <String, dynamic>{};
    for (final entry in argMap.entries) {
      final keyLower = entry.key.toLowerCase();
      if (sensitiveKeys.any((k) => keyLower.contains(k))) {
        masked[entry.key] = '<REDACTED>';
      } else {
        masked[entry.key] = entry.value;
      }
    }
    return masked;
  }

  void _logStart(String mode, BaseTask task) {
    final maskedArgs = _maskArguments(task.argMap);
    logger.d(
      '[FFI $mode] 🚀 Start: ${task.constMeta.debugName} | Args: $maskedArgs',
    );
  }

  void _logSuccess(
    String mode,
    BaseTask task,
    Stopwatch stopwatch,
    Object? result,
  ) {
    logger.d(
      '[FFI $mode] ✅ Success: ${task.constMeta.debugName} in ${stopwatch.elapsedMilliseconds}ms | Result: $result',
    );
  }

  void _logError(
    String mode,
    BaseTask task,
    Stopwatch stopwatch,
    Object error,
    StackTrace stackTrace,
  ) {
    logger.e(
      '[FFI $mode] ❌ Error: ${task.constMeta.debugName} in ${stopwatch.elapsedMilliseconds}ms',
      error: error,
      stackTrace: stackTrace,
    );
  }

  @override
  Future<S> executeNormal<S, E extends Object>(NormalTask<S, E> task) async {
    // Skip logging if the return type is BridgeSubscription (e.g., stream setup)
    if (S == BridgeSubscription) {
      return super.executeNormal(task);
    }

    // Monotonic: a wall-clock adjustment mid-call must not skew the duration.
    final stopwatch = Stopwatch()..start();
    _logStart('Normal', task);
    try {
      final result = await super.executeNormal(task);
      _logSuccess('Normal', task, stopwatch, result);
      return result;
    } catch (e, s) {
      _logError('Normal', task, stopwatch, e, s);
      rethrow;
    }
  }

  @override
  S executeSync<S, E extends Object, WireSyncType>(
    SyncTask<S, E, WireSyncType> task,
  ) {
    // Monotonic: a wall-clock adjustment mid-call must not skew the duration.
    final stopwatch = Stopwatch()..start();
    _logStart('Sync', task);
    try {
      final result = super.executeSync(task);
      _logSuccess('Sync', task, stopwatch, result);
      return result;
    } catch (e, s) {
      _logError('Sync', task, stopwatch, e, s);
      rethrow;
    }
  }
}
