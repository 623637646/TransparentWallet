import 'dart:async';

import 'package:collection/collection.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:janus_wallet/src/rust/api/context.dart';
import 'package:janus_wallet/src/rust/utils/bridge_helper.dart';
import 'package:janus_wallet/src/utils/app_context.dart';

/// Starts a Rust `*_stream` subscription, wiring the given callbacks.
typedef SubscriptionBuilder<T, E extends Object> =
    Future<BridgeSubscription> Function(
      Context context,
      FutureOr<void> Function(T) onNext,
      FutureOr<void> Function(E?) onTermination,
    );

/// Builds the child for the latest stream value.
typedef ValueWidgetBuilder<T> = Widget Function(BuildContext context, T data);

/// Subscribes to a Rust `*_stream` API and rebuilds on every value.
///
/// `T` is the item type, `E` the error type (`BridgeNever` for infallible
/// streams, `String` for text lookups). The subscription is disposed with the
/// widget, or re-created when [keys] change.
///
/// ```dart
/// RustStreamBuilder<bool, BridgeNever>(
///   subscriptionBuilder: (ctx, onNext, onTermination) =>
///       ctx.hasPinStream(onNext: onNext, onTermination: onTermination),
///   initialData: false,
///   builder: (context, hasPin) => Text(hasPin ? 'Modify PIN' : 'Create PIN'),
/// )
/// ```
class RustStreamBuilder<T, E extends Object> extends ConsumerStatefulWidget {
  /// Invokes the Rust subscription API.
  final SubscriptionBuilder<T, E> subscriptionBuilder;

  /// Builds the child for each emitted value.
  final ValueWidgetBuilder<T> builder;

  /// Rendered immediately, before the first event.
  final T? initialData;

  /// Shown while waiting for the first event when [initialData] is null.
  /// Defaults to an empty box.
  final WidgetBuilder? loadingBuilder;

  /// Shown when the stream terminates with an error. Defaults to red text.
  final Widget Function(BuildContext context, Object error)? errorBuilder;

  /// Re-subscribe when any of these change (compared by content, so a `Map`
  /// of arguments is fine). `null` subscribes once for the widget's lifetime.
  final List<Object?>? keys;

  const RustStreamBuilder({
    super.key,
    required this.subscriptionBuilder,
    required this.builder,
    this.initialData,
    this.loadingBuilder,
    this.errorBuilder,
    this.keys,
  });

  @override
  ConsumerState<RustStreamBuilder<T, E>> createState() =>
      _RustStreamBuilderState<T, E>();
}

class _RustStreamBuilderState<T, E extends Object>
    extends ConsumerState<RustStreamBuilder<T, E>> {
  late Stream<T> _stream;

  @override
  void initState() {
    super.initState();
    _initStream();
  }

  void _initStream() {
    final context = ref.appContext;
    _stream = _convertSubscriptionToStream<T, E>((onNext, onTermination) {
      return widget.subscriptionBuilder(context, onNext, onTermination);
    });
  }

  @override
  void didUpdateWidget(RustStreamBuilder<T, E> oldWidget) {
    super.didUpdateWidget(oldWidget);
    // Only re-subscribe when the keys change, not on every parent rebuild.
    if (!const DeepCollectionEquality().equals(oldWidget.keys, widget.keys)) {
      setState(() {
        _initStream();
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    return StreamBuilder<T>(
      stream: _stream,
      initialData: widget.initialData,
      builder: (context, snapshot) {
        // Handle stream error state
        if (snapshot.hasError) {
          if (widget.errorBuilder != null) {
            return widget.errorBuilder!(context, snapshot.error!);
          }
          return Center(
            child: Text(
              'Rust Subscription Error: ${snapshot.error}',
              style: const TextStyle(color: Colors.red),
            ),
          );
        }

        // Handle loading state. `snapshot.hasData` alone is not sufficient: for a
        // nullable [T] a legitimately emitted `null` must still reach [builder],
        // so only treat the stream as loading while no event has arrived yet.
        final isWaiting =
            snapshot.connectionState == ConnectionState.waiting ||
            snapshot.connectionState == ConnectionState.none;
        if (isWaiting && !snapshot.hasData) {
          if (widget.loadingBuilder != null) {
            return widget.loadingBuilder!(context);
          }
          return const SizedBox.shrink();
        }

        // Render target widget with active data
        return widget.builder(context, snapshot.data as T);
      },
    );
  }
}

/// Adapts the callback-based FRB subscription to a [Stream]; cancelling the
/// stream disposes the subscription.
Stream<T> _convertSubscriptionToStream<T, E extends Object>(
  Future<BridgeSubscription> Function(
    FutureOr<void> Function(T) onNext,
    FutureOr<void> Function(E?) onTermination,
  )
  subscriptionBuilder,
) {
  final controller = StreamController<T>();

  void onNext(T value) {
    if (controller.isClosed) return;
    controller.add(value);
  }

  void onTermination(E? error) {
    if (controller.isClosed) return;
    if (error != null) {
      controller.addError(error);
    } else {
      controller.close();
    }
  }

  final sub = subscriptionBuilder(onNext, onTermination);
  controller.onCancel = () async => (await sub).dispose();
  return controller.stream;
}
