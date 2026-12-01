import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../rust/api/app_mode.dart';
import '../rust/utils/never.dart';
import '../utils/app_context.dart';
import '../utils/design_tokens.dart';
import 'common/rust_stream_builder.dart';
import 'common/loading_overlay.dart';
import 'onboarding_screen.dart';
import 'cold_wallet_home.dart';
import 'hot_wallet_home.dart';

/// Root widget: waits for [appContextProvider], then renders the
/// `MaterialApp` for the current [AppMode] and animates mode switches.
///
/// ```dart
/// runApp(const ProviderScope(child: MyApp()));
/// ```
class MyApp extends ConsumerWidget {
  const MyApp({super.key});

  static final Map<AppMode, GlobalKey> _appKeys = {
    AppMode.init: GlobalKey(debugLabel: 'init_app'),
    AppMode.coldWallet: GlobalKey(debugLabel: 'cold_app'),
    AppMode.hotWallet: GlobalKey(debugLabel: 'hot_app'),
  };

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final contextAsync = ref.watch(appContextProvider);

    return contextAsync.when(
      skipLoadingOnRefresh: false,
      loading: () => const SizedBox.shrink(),
      error: (error, stack) => _buildApp(
        mode: AppMode.init,
        home: _BootstrapErrorScreen(
          message: 'Failed to initialize app: $error',
        ),
      ),
      data: (rustContext) {
        return RustStreamBuilder<AppMode, BridgeNever>(
          subscriptionBuilder: (rustContext, onNext, onTermination) =>
              rustContext.appModeStream(
                onNext: onNext,
                onTermination: onTermination,
              ),
          errorBuilder: (context, error) => _buildApp(
            mode: AppMode.init,
            home: _BootstrapErrorScreen(message: 'Error: $error'),
          ),
          builder: (context, mode) {
            return AppModeRevealSwitcher(mode: mode);
          },
        );
      },
    );
  }

  /// Home page for [mode].
  static Widget _buildPageForMode(AppMode mode) {
    switch (mode) {
      case AppMode.init:
        return const OnboardingScreen();
      case AppMode.coldWallet:
        return const ColdWalletHome();
      case AppMode.hotWallet:
        return const HotWalletHome();
    }
  }

  /// Full app (theme + `MaterialApp` + home) for [mode].
  static Widget _buildAppForMode(AppMode mode) {
    return _buildApp(mode: mode, home: _buildPageForMode(mode));
  }

  /// `DesignTheme` → `MaterialApp` → [home], with [GlobalLoadingOverlay] on top.
  /// Keyed per mode so both apps can coexist during the reveal animation.
  static Widget _buildApp({required AppMode mode, required Widget home}) {
    final tokens = DesignTokens.of(mode);
    return DesignTheme(
      key: _appKeys[mode],
      tokens: tokens,
      child: MaterialApp(
        title: 'Janus Wallet',
        debugShowCheckedModeBanner: false,
        theme: ThemeData(
          fontFamily: 'Inter',
          colorScheme: ColorScheme.fromSeed(
            seedColor: tokens.colors.primary,
            primary: tokens.colors.primary,
            surface: tokens.colors.canvas,
          ),
          useMaterial3: true,
        ),
        home: home,
        builder: (context, child) {
          return Stack(children: [?child, const GlobalLoadingOverlay()]);
        },
      ),
    );
  }
}

/// Shown when the Rust core fails to start. Not localized: Rust is down.
class _BootstrapErrorScreen extends StatelessWidget {
  final String message;

  const _BootstrapErrorScreen({required this.message});

  @override
  Widget build(BuildContext context) {
    final tokens = DesignTokens.of(AppMode.init);
    return Scaffold(
      backgroundColor: tokens.colors.canvas,
      body: Center(
        child: Padding(
          padding: EdgeInsets.all(DesignTokens.spacing.lg),
          child: Text(
            message,
            style: DesignTokens.typography.body.copyWith(
              color: tokens.colors.ink,
            ),
            textAlign: TextAlign.center,
          ),
        ),
      ),
    );
  }
}

/// Cross-fades between modes with a circular reveal: the old app stays
/// underneath (input disabled) while the new one expands from the center.
class AppModeRevealSwitcher extends StatefulWidget {
  final AppMode mode;

  const AppModeRevealSwitcher({super.key, required this.mode});

  @override
  State<AppModeRevealSwitcher> createState() => _AppModeRevealSwitcherState();
}

class _AppModeRevealSwitcherState extends State<AppModeRevealSwitcher>
    with SingleTickerProviderStateMixin {
  late final AnimationController _controller;
  AppMode? _previousMode;
  AppMode? _currentMode;

  @override
  void initState() {
    super.initState();
    _currentMode = widget.mode;
    _controller = AnimationController(
      vsync: this,
      duration: const Duration(milliseconds: 650),
    );

    _controller.addStatusListener((status) {
      if (status == AnimationStatus.completed) {
        setState(() {
          _previousMode = null;
          _controller.reset();
        });
      }
    });
  }

  @override
  void didUpdateWidget(covariant AppModeRevealSwitcher oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.mode != oldWidget.mode) {
      setState(() {
        _previousMode = oldWidget.mode;
        _currentMode = widget.mode;
      });
      _controller.forward(from: 0.0);
    }
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final prev = _previousMode;
    final curr = _currentMode!;

    if (prev == null) {
      return MyApp._buildAppForMode(curr);
    }

    return Stack(
      textDirection: TextDirection.ltr,
      children: [
        IgnorePointer(ignoring: true, child: MyApp._buildAppForMode(prev)),
        AnimatedBuilder(
          animation: _controller,
          builder: (context, child) {
            return ClipPath(
              clipper: RadialRevealClipper(fraction: _controller.value),
              child: child,
            );
          },
          child: MyApp._buildAppForMode(curr),
        ),
      ],
    );
  }
}

/// Clips to a centered circle whose radius grows with [fraction] (0–1).
class RadialRevealClipper extends CustomClipper<Path> {
  final double fraction;

  RadialRevealClipper({required this.fraction});

  @override
  Path getClip(Size size) {
    final path = Path();
    final center = Offset(size.width / 2, size.height / 2);
    final maxRadius =
        math.sqrt(size.width * size.width + size.height * size.height) / 2;
    final radius = maxRadius * fraction;

    path.addOval(Rect.fromCircle(center: center, radius: radius));
    return path;
  }

  @override
  bool shouldReclip(covariant RadialRevealClipper oldClipper) {
    return oldClipper.fraction != fraction;
  }
}
