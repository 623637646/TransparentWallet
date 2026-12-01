import 'dart:math' as math;
import 'dart:ui';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../rust/api/app_mode.dart';
import '../rust/api/localization.dart';
import '../rust/utils/never.dart';
import '../utils/app_context.dart';
import '../utils/design_tokens.dart';
import '../utils/logger.dart';
import 'common/language_selection_bottom_sheet.dart';
import 'common/localized_text.dart';
import 'common/rust_stream_builder.dart';

/// First-run carousel shown while the app mode is [AppMode.init]. The last
/// page lets the user pick Cold or Hot Wallet, which switches the whole app.
class OnboardingScreen extends ConsumerStatefulWidget {
  const OnboardingScreen({super.key});

  @override
  ConsumerState<OnboardingScreen> createState() => _OnboardingScreenState();
}

class _OnboardingScreenState extends ConsumerState<OnboardingScreen> {
  final PageController _pageController = PageController();
  int _currentPage = 0;
  static const int _numPages = 4;

  @override
  void dispose() {
    _pageController.dispose();
    super.dispose();
  }

  void _onPageChanged(int page) {
    setState(() {
      _currentPage = page;
    });
  }

  /// Persists the chosen mode; `MyApp` reacts by swapping the root widget.
  Future<void> _selectAppMode(AppMode mode) async {
    try {
      final appContext = ref.appContext;
      await appContext.setAppMode(appMode: mode);
    } catch (error, stackTrace) {
      logger.e('Failed to set app mode', error: error, stackTrace: stackTrace);
    }
  }

  @override
  Widget build(BuildContext context) {
    final tokens = DesignTheme.of(context);
    final btnPrimary = tokens.components.buttonPrimary;
    final btnSecondary = tokens.components.buttonSecondaryPill;

    return Scaffold(
      backgroundColor: tokens.colors.canvas,
      body: SafeArea(
        child: Column(
          children: [
            // Top Bar with Language Selector
            Padding(
              padding: EdgeInsets.symmetric(
                horizontal: DesignTokens.spacing.lg,
                vertical: DesignTokens.spacing.xs,
              ),
              child: Row(
                mainAxisAlignment: MainAxisAlignment.end,
                children: [_buildLanguageButton(context)],
              ),
            ),
            // Carousel Pages
            Expanded(
              child: PageView(
                controller: _pageController,
                onPageChanged: _onPageChanged,
                children: [
                  _buildSlide(
                    pageIndex: 0,
                    icon: Icons.account_balance_wallet_outlined,
                    titleKey: 'onboarding-title-1',
                    bodyKey: 'onboarding-body-1',
                  ),
                  _buildSlide(
                    pageIndex: 1,
                    icon: Icons.ac_unit_outlined,
                    titleKey: 'onboarding-title-cold',
                    bodyKey: 'onboarding-body-cold',
                  ),
                  _buildSlide(
                    pageIndex: 2,
                    icon: Icons.local_fire_department_outlined,
                    titleKey: 'onboarding-title-hot',
                    bodyKey: 'onboarding-body-hot',
                  ),
                  _buildSlide(
                    pageIndex: 3,
                    icon: Icons.security_outlined,
                    titleKey: 'onboarding-title-3',
                    bodyKey: 'onboarding-body-3',
                  ),
                ],
              ),
            ),

            // Bottom Navigation and Controls
            Padding(
              padding: EdgeInsets.only(
                left: DesignTokens.spacing.lg,
                right: DesignTokens.spacing.lg,
                bottom: DesignTokens.spacing.xl,
                top: 16.0,
              ),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  // Fixed height so the indicators don't jump when buttons appear.
                  SizedBox(
                    height: 124,
                    child: AnimatedSwitcher(
                      duration: const Duration(milliseconds: 300),
                      transitionBuilder:
                          (Widget child, Animation<double> animation) {
                            return FadeTransition(
                              opacity: animation,
                              child: child,
                            );
                          },
                      child: _currentPage < _numPages - 1
                          ? const SizedBox.shrink(
                              key: ValueKey('empty_actions'),
                            )
                          : Column(
                              key: const ValueKey('mode_buttons'),
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                SizedBox(
                                  width: double.infinity,
                                  height: 54,
                                  child: ElevatedButton(
                                    onPressed: () =>
                                        _selectAppMode(AppMode.coldWallet),
                                    style: ElevatedButton.styleFrom(
                                      backgroundColor:
                                          btnPrimary.backgroundColor,
                                      foregroundColor: btnPrimary.textColor,
                                      elevation: 0,
                                      padding: btnPrimary.padding,
                                      shape: RoundedRectangleBorder(
                                        borderRadius: btnPrimary.borderRadius,
                                      ),
                                    ),
                                    child: LocalizedText(
                                      'onboarding-btn-cold',
                                      style: DesignTokens.typography.body
                                          .copyWith(
                                            fontWeight: FontWeight.w600,
                                            color: btnPrimary.textColor,
                                          ),
                                    ),
                                  ),
                                ),
                                const SizedBox(height: 16.0),
                                SizedBox(
                                  width: double.infinity,
                                  height: 54,
                                  child: OutlinedButton(
                                    onPressed: () =>
                                        _selectAppMode(AppMode.hotWallet),
                                    style: OutlinedButton.styleFrom(
                                      backgroundColor:
                                          btnSecondary.backgroundColor,
                                      foregroundColor: btnSecondary.textColor,
                                      side: btnSecondary.border,
                                      elevation: 0,
                                      padding: btnSecondary.padding,
                                      shape: RoundedRectangleBorder(
                                        borderRadius: btnSecondary.borderRadius,
                                      ),
                                    ),
                                    child: LocalizedText(
                                      'onboarding-btn-hot',
                                      style: DesignTokens.typography.body
                                          .copyWith(
                                            fontWeight: FontWeight.w600,
                                            color: btnSecondary.textColor,
                                          ),
                                    ),
                                  ),
                                ),
                              ],
                            ),
                    ),
                  ),
                  const SizedBox(height: 24.0),

                  Row(
                    mainAxisAlignment: MainAxisAlignment.center,
                    children: List.generate(
                      _numPages,
                      (index) => AnimatedContainer(
                        duration: const Duration(milliseconds: 200),
                        margin: const EdgeInsets.symmetric(horizontal: 4.0),
                        height: 8.0,
                        width: _currentPage == index ? 24.0 : 8.0,
                        decoration: BoxDecoration(
                          color: _currentPage == index
                              ? tokens.colors.primary
                              : tokens.colors.surfaceChipTranslucent,
                          borderRadius: BorderRadius.circular(4.0),
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  /// One carousel page: animated icon, title, body.
  Widget _buildSlide({
    required int pageIndex,
    required IconData icon,
    required String titleKey,
    required String bodyKey,
  }) {
    final tokens = DesignTheme.of(context);
    return Padding(
      padding: EdgeInsets.symmetric(horizontal: DesignTokens.spacing.xl),
      child: Center(
        child: SingleChildScrollView(
          child: Column(
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              OnboardingAnimatedIcon(
                pageIndex: pageIndex,
                isActive: _currentPage == pageIndex,
                icon: icon,
              ),
              SizedBox(height: DesignTokens.spacing.xxl),
              LocalizedText(
                titleKey,
                textAlign: TextAlign.center,
                style: DesignTokens.typography.lead.copyWith(
                  color: tokens.colors.ink,
                ),
              ),
              const SizedBox(height: 16.0),
              LocalizedText(
                bodyKey,
                textAlign: TextAlign.center,
                style: DesignTokens.typography.body.copyWith(
                  color: tokens.colors.bodyMuted,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  /// Label for the language chip. For "system" it mirrors Rust's negotiation
  /// (first `zh*`/`en*` locale wins, default English).
  String _getActiveLanguageName(Language? selectedLang) {
    if (selectedLang == Language.chinese) {
      return '简体中文';
    } else if (selectedLang == Language.english) {
      return 'English';
    } else {
      final systemLocales = PlatformDispatcher.instance.locales;
      for (final locale in systemLocales) {
        final code = locale.languageCode.toLowerCase();
        if (code.startsWith('zh')) {
          return '简体中文';
        } else if (code.startsWith('en')) {
          return 'English';
        }
      }
      return 'English';
    }
  }

  /// Top-right chip showing the active language; opens the language sheet.
  Widget _buildLanguageButton(BuildContext context) {
    final tokens = DesignTheme.of(context);

    Widget buildButton(Language? selectedLang) {
      final activeLanguageName = _getActiveLanguageName(selectedLang);
      return InkWell(
        onTap: () => LanguageSelectionBottomSheet.show(context),
        borderRadius: DesignTokens.rounded.pill,
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 14.0, vertical: 8.0),
          decoration: BoxDecoration(
            color: tokens.colors.surfaceChipTranslucent,
            borderRadius: DesignTokens.rounded.pill,
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(
                Icons.language_outlined,
                size: 16.0,
                color: tokens.colors.inkMuted80,
              ),
              const SizedBox(width: 6.0),
              Text(
                activeLanguageName,
                style: DesignTokens.typography.captionStrong.copyWith(
                  color: tokens.colors.inkMuted80,
                ),
              ),
            ],
          ),
        ),
      );
    }

    return RustStreamBuilder<Language?, BridgeNever>(
      subscriptionBuilder: (rustContext, onNext, onTermination) => rustContext
          .languageStream(onNext: onNext, onTermination: onTermination),
      loadingBuilder: (context) => buildButton(null),
      builder: (context, selectedLang) => buildButton(selectedLang),
    );
  }
}

/// Circular icon badge; pages 1 (cold: slow spin + breathe) and 2 (hot:
/// pulsing ring) animate while [isActive], the others are static.
class OnboardingAnimatedIcon extends StatefulWidget {
  final int pageIndex;
  final bool isActive;
  final IconData icon;

  const OnboardingAnimatedIcon({
    super.key,
    required this.pageIndex,
    required this.isActive,
    required this.icon,
  });

  @override
  State<OnboardingAnimatedIcon> createState() => _OnboardingAnimatedIconState();
}

class _OnboardingAnimatedIconState extends State<OnboardingAnimatedIcon>
    with SingleTickerProviderStateMixin {
  late final AnimationController _controller;

  bool _hasAnimation(int index) => index == 1 || index == 2;

  @override
  void initState() {
    super.initState();
    _controller = AnimationController(vsync: this, duration: _getDuration());
    if (widget.isActive && _hasAnimation(widget.pageIndex)) {
      _controller.repeat();
    }
  }

  Duration _getDuration() {
    switch (widget.pageIndex) {
      case 1:
        return const Duration(milliseconds: 12000); // cold: one slow turn
      case 2:
        return const Duration(milliseconds: 2000); // hot: one pulse
      default:
        return const Duration(seconds: 2);
    }
  }

  @override
  void didUpdateWidget(covariant OnboardingAnimatedIcon oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.isActive != oldWidget.isActive) {
      if (widget.isActive && _hasAnimation(widget.pageIndex)) {
        _controller.repeat();
      } else {
        _controller.stop();
        _controller.reset();
      }
    }
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final tokens = DesignTheme.of(context);
    final staticChild = Container(
      width: 120,
      height: 120,
      decoration: BoxDecoration(
        color: tokens.colors.canvasParchment,
        shape: BoxShape.circle,
      ),
      child: Icon(widget.icon, size: 56, color: tokens.colors.ink),
    );

    if (!_hasAnimation(widget.pageIndex)) {
      return staticChild;
    }

    return AnimatedBuilder(
      animation: _controller,
      builder: (context, child) {
        final double val = _controller.value;
        switch (widget.pageIndex) {
          case 1: // Cold Wallet: Slow rotation + breathing
            final double angle = val * 2 * math.pi;
            final double scale = 1.0 + math.sin(val * 4 * math.pi) * 0.03;
            return Transform.rotate(
              angle: angle,
              child: Transform.scale(scale: scale, child: child),
            );
          case 2: // Hot Wallet: Pulsing shield (outer ring ripples)
            final double pulseVal = val;
            final double pulseScale = 1.0 + pulseVal * 0.5;
            // Fade the ring through its color's alpha, not an `Opacity`
            // widget: `Opacity` forces a saveLayer on every frame.
            final double pulseOpacity = (1.0 - pulseVal).clamp(0.0, 1.0);
            return Stack(
              alignment: Alignment.center,
              children: [
                Transform.scale(
                  scale: pulseScale,
                  child: Container(
                    width: 120,
                    height: 120,
                    decoration: BoxDecoration(
                      shape: BoxShape.circle,
                      border: Border.all(
                        color: tokens.colors.primary.withValues(
                          alpha: 0.3 * pulseOpacity,
                        ),
                        width: 2.0,
                      ),
                    ),
                  ),
                ),
                child!,
              ],
            );
          default:
            return child!;
        }
      },
      child: staticChild,
    );
  }
}
