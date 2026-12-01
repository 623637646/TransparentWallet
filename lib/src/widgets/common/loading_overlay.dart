import 'dart:math' as math;
import 'dart:ui';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../utils/design_tokens.dart';

/// Toggles [GlobalLoadingOverlay].
///
/// ```dart
/// final loading = ref.read(globalLoadingProvider.notifier);
/// loading.show();
/// try { await ref.appContext.createPin(pin: digits); } finally { loading.hide(); }
/// ```
final globalLoadingProvider = NotifierProvider<GlobalLoadingNotifier, bool>(
  GlobalLoadingNotifier.new,
);

class GlobalLoadingNotifier extends Notifier<bool> {
  @override
  bool build() => false;

  void show() => state = true;
  void hide() => state = false;
}

/// Full-screen blurred overlay with a spinner that blocks all input while
/// [globalLoadingProvider] is `true`. Mounted by `MyApp` above the navigator.
class GlobalLoadingOverlay extends ConsumerWidget {
  const GlobalLoadingOverlay({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final isLoading = ref.watch(globalLoadingProvider);
    if (!isLoading) return const SizedBox.shrink();

    final tokens = DesignTheme.of(context);

    // BlockSemantics hides the app underneath from screen readers, as a modal
    // route does; the ModalBarrier swallows every pointer event.
    return BlockSemantics(
      child: Stack(
        children: [
          const Positioned.fill(child: ModalBarrier(dismissible: false)),
          Positioned.fill(
            child: BackdropFilter(
              filter: ImageFilter.blur(sigmaX: 8.0, sigmaY: 8.0),
              child: Container(
                color: tokens.colors.canvas.withValues(alpha: 0.3),
              ),
            ),
          ),
          // Its own layer, so the spinning does not repaint the blur each frame.
          const Center(child: RepaintBoundary(child: ElegantSpinner())),
        ],
      ),
    );
  }
}

/// Rotating gradient-arc spinner in the theme's primary color.
class ElegantSpinner extends StatefulWidget {
  const ElegantSpinner({super.key});

  @override
  State<ElegantSpinner> createState() => _ElegantSpinnerState();
}

class _ElegantSpinnerState extends State<ElegantSpinner>
    with SingleTickerProviderStateMixin {
  late final AnimationController _controller;

  @override
  void initState() {
    super.initState();
    _controller = AnimationController(
      vsync: this,
      duration: const Duration(milliseconds: 1000),
    )..repeat();
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final tokens = DesignTheme.of(context);

    // Only the transform changes per frame; the boundary lets the arc be
    // painted once and its layer reused at every angle.
    return RotationTransition(
      turns: _controller,
      child: RepaintBoundary(
        child: CustomPaint(
          size: const Size(60.0, 60.0),
          painter: _SpinnerPainter(color: tokens.colors.primary),
        ),
      ),
    );
  }
}

class _SpinnerPainter extends CustomPainter {
  final Color color;

  _SpinnerPainter({required this.color});

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()
      ..strokeWidth = 4.5
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round;

    final rect = Rect.fromLTWH(0.0, 0.0, size.width, size.height);

    // Tail fades out.
    final gradient = SweepGradient(
      startAngle: 0.0,
      endAngle: math.pi * 2,
      colors: [
        color.withValues(alpha: 0.0),
        color.withValues(alpha: 0.25),
        color.withValues(alpha: 0.65),
        color,
      ],
      stops: const [0.0, 0.25, 0.65, 1.0],
      transform: const GradientRotation(-math.pi / 2),
    );

    paint.shader = gradient.createShader(rect);

    // ~300° arc leaves a visible gap.
    canvas.drawArc(rect, 0.0, math.pi * 1.67, false, paint);
  }

  @override
  bool shouldRepaint(covariant _SpinnerPainter oldDelegate) {
    return oldDelegate.color != color;
  }
}
