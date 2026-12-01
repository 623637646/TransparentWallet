import 'dart:async';

import 'package:collection/collection.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../rust/api/pin.dart';
import '../../utils/app_context.dart';
import '../../utils/design_tokens.dart';
import '../../utils/logger.dart';
import 'localized_text.dart';
import 'toast.dart';
import 'loading_overlay.dart';

/// What the sheet is for. `modify` chains verify-old → enter-new → confirm.
enum PinBottomSheetMode { create, modify, verify }

/// Internal step of the PIN state machine.
enum PinStep {
  createEnterNew,
  createConfirmNew,
  modifyEnterOld,
  verifyEnterCurrent,
}

/// 6-digit PIN entry sheet with a custom keypad.
///
/// Talks to the Rust core directly, shows remaining attempts on failure and
/// dismisses itself when the attempt limit wipes the app.
///
/// ```dart
/// final ok = await PinBottomSheet.show(context, mode: PinBottomSheetMode.verify);
/// if (ok == true) { /* unlocked */ }
/// ```
class PinBottomSheet extends ConsumerStatefulWidget {
  final PinBottomSheetMode mode;

  const PinBottomSheet({super.key, required this.mode});

  /// Opens the sheet. Resolves `true` on success, `false`/`null` otherwise.
  static Future<bool?> show(
    BuildContext context, {
    required PinBottomSheetMode mode,
  }) {
    final tokens = DesignTheme.of(context);
    return showModalBottomSheet<bool>(
      context: context,
      backgroundColor: tokens.colors.canvasParchment,
      isScrollControlled: true,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.only(
          topLeft: Radius.circular(DesignTokens.rounded.lg.topLeft.x),
          topRight: Radius.circular(DesignTokens.rounded.lg.topRight.x),
        ),
      ),
      builder: (context) => Padding(
        padding: EdgeInsets.only(
          bottom: MediaQuery.of(context).viewInsets.bottom,
        ),
        child: PinBottomSheet(mode: mode),
      ),
    );
  }

  @override
  ConsumerState<PinBottomSheet> createState() => _PinBottomSheetState();
}

class _PinBottomSheetState extends ConsumerState<PinBottomSheet> {
  late PinStep _step;
  final List<int> _firstPin = [];
  final List<int> _oldPin = [];
  final List<int> _currentInput = [];

  /// Fluent id of the error under the dots. Deliberately kept while the user
  /// types the next attempt (key taps and backspace don't touch it), so the
  /// reason stays readable; only a submit or a step change replaces it.
  String? _errorMessage;
  Map<String, String>? _errorArgs;
  bool _isProcessing = false;

  @override
  void initState() {
    super.initState();
    switch (widget.mode) {
      case PinBottomSheetMode.create:
        _step = PinStep.createEnterNew;
        break;
      case PinBottomSheetMode.modify:
        _step = PinStep.modifyEnterOld;
        break;
      case PinBottomSheetMode.verify:
        _step = PinStep.verifyEnterCurrent;
        break;
    }
  }

  void _onKeyTap(int digit) {
    if (_isProcessing) return;
    if (_currentInput.length < 6) {
      setState(() {
        _currentInput.add(digit);
      });
      if (_currentInput.length == 6) {
        _onSubmit();
      }
    }
  }

  void _onBackspace() {
    if (_isProcessing) return;
    if (_currentInput.isNotEmpty) {
      setState(() {
        _currentInput.removeLast();
      });
    }
  }

  Future<void> _onSubmit() async {
    setState(() {
      _isProcessing = true;
    });
    // Capture the notifier before any `await`: the sheet may be popped (and this
    // state disposed) before `finally` runs, but the overlay must still be hidden.
    final loading = ref.read(globalLoadingProvider.notifier);
    loading.show();

    try {
      switch (_step) {
        case PinStep.createEnterNew:
          _firstPin.clear();
          _firstPin.addAll(_currentInput);
          setState(() {
            _errorMessage = null;
            _errorArgs = null;
            _currentInput.clear();
            _step = PinStep.createConfirmNew;
          });
          break;

        case PinStep.createConfirmNew:
          if (const ListEquality<int>().equals(_firstPin, _currentInput)) {
            final appContext = ref.appContext;
            if (widget.mode == PinBottomSheetMode.modify) {
              final result = await appContext.updatePin(
                oldPin: _oldPin,
                newPin: _currentInput,
              );
              if (result is PinAttemptResult_Success) {
                if (mounted) {
                  Toast.show(context, 'pin-modify-success');
                  Navigator.of(context).pop(true);
                }
              } else if (result is PinAttemptResult_Failed) {
                _onPinAttemptFailed(result, nextStep: PinStep.modifyEnterOld);
              }
            } else {
              await appContext.createPin(pin: _currentInput);
              if (mounted) {
                Toast.show(context, 'pin-create-success');
                Navigator.of(context).pop(true);
              }
            }
          } else {
            setState(() {
              _errorMessage = 'pin-mismatch';
              _errorArgs = null;
              _currentInput.clear();
              _step = PinStep.createEnterNew;
            });
          }
          break;

        case PinStep.modifyEnterOld:
          final appContext = ref.appContext;
          final result = await appContext.verifyPin(pin: _currentInput);
          if (result is PinAttemptResult_Success) {
            if (!mounted) return;
            _oldPin.clear();
            _oldPin.addAll(_currentInput);
            setState(() {
              _errorMessage = null;
              _errorArgs = null;
              _currentInput.clear();
              _step = PinStep.createEnterNew;
            });
          } else if (result is PinAttemptResult_Failed) {
            _onPinAttemptFailed(result);
          }
          break;

        case PinStep.verifyEnterCurrent:
          final appContext = ref.appContext;
          final result = await appContext.verifyPin(pin: _currentInput);
          if (result is PinAttemptResult_Success) {
            if (mounted) {
              Toast.show(context, 'pin-verify-success');
              Navigator.of(context).pop(true);
            }
          } else if (result is PinAttemptResult_Failed) {
            _onPinAttemptFailed(result);
          }
          break;
      }
    } catch (error, stackTrace) {
      // A failure here is the operation going wrong — secure storage, the database — not a wrong
      // PIN. Reporting it as 'pin-incorrect' would send the user guessing again and could burn
      // the remaining attempts, which wipes the wallet.
      logger.e('PIN operation failed', error: error, stackTrace: stackTrace);
      if (mounted) {
        setState(() {
          _errorMessage = 'pin-operation-failed';
          _errorArgs = null;
          _currentInput.clear();
        });
      }
    } finally {
      loading.hide();
      if (mounted) {
        setState(() {
          _isProcessing = false;
        });
      }
    }
  }

  /// Shows remaining attempts, or closes the sheet when the app is being wiped.
  void _onPinAttemptFailed(
    PinAttemptResult_Failed result, {
    PinStep? nextStep,
  }) {
    if (!mounted) return;
    if (result.field0 == 0) {
      Navigator.of(context).pop(false);
      return;
    }
    setState(() {
      _errorMessage = 'pin-incorrect';
      _errorArgs = {'attempts': result.field0.toString()};
      _currentInput.clear();
      if (nextStep != null) {
        _step = nextStep;
      }
    });
  }

  String _getPromptKey() {
    switch (_step) {
      case PinStep.createEnterNew:
        return 'pin-enter-new';
      case PinStep.createConfirmNew:
        return 'pin-confirm-new';
      case PinStep.modifyEnterOld:
        return 'pin-enter-old';
      case PinStep.verifyEnterCurrent:
        return 'pin-enter-current';
    }
  }

  Widget _buildKeyRow(List<dynamic> keys) {
    return Row(
      mainAxisAlignment: MainAxisAlignment.spaceEvenly,
      children: keys.map<Widget>((keyVal) {
        if (keyVal == null) {
          return const Expanded(child: SizedBox.shrink());
        }
        return Expanded(child: Center(child: _buildKeyButton(keyVal)));
      }).toList(),
    );
  }

  Widget _buildKeyButton(dynamic keyVal) {
    final tokens = DesignTheme.of(context);
    final isBackspace = keyVal is IconData;

    return Container(
      margin: EdgeInsets.all(DesignTokens.spacing.xs),
      width: 68.0,
      height: 68.0,
      decoration: BoxDecoration(
        color: tokens.colors.surfaceTile1,
        shape: BoxShape.circle,
      ),
      child: Material(
        color: Colors.transparent,
        child: InkWell(
          customBorder: const CircleBorder(),
          onTap: isBackspace ? _onBackspace : () => _onKeyTap(keyVal as int),
          child: Center(
            child: isBackspace
                ? Icon(keyVal, color: tokens.colors.ink, size: 24.0)
                : Text(
                    keyVal.toString(),
                    style: DesignTokens.typography.lead.copyWith(
                      color: tokens.colors.ink,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
          ),
        ),
      ),
    );
  }

  Widget _buildPinIndicators() {
    final tokens = DesignTheme.of(context);
    return Row(
      mainAxisAlignment: MainAxisAlignment.center,
      children: List.generate(6, (index) {
        final isActive = index < _currentInput.length;
        return AnimatedContainer(
          duration: const Duration(milliseconds: 150),
          margin: EdgeInsets.symmetric(horizontal: DesignTokens.spacing.xs),
          width: 14.0,
          height: 14.0,
          decoration: BoxDecoration(
            shape: BoxShape.circle,
            color: isActive ? tokens.colors.primary : Colors.transparent,
            border: Border.all(
              color: isActive ? tokens.colors.primary : tokens.colors.bodyMuted,
              width: 2.0,
            ),
          ),
        );
      }),
    );
  }

  @override
  Widget build(BuildContext context) {
    final tokens = DesignTheme.of(context);

    return SafeArea(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          // Drag Handle
          Container(
            margin: EdgeInsets.symmetric(vertical: DesignTokens.spacing.xs),
            width: 36.0,
            height: 4.0,
            decoration: BoxDecoration(
              color: tokens.colors.bodyMuted.withValues(alpha: 0.3),
              borderRadius: DesignTokens.rounded.pill,
            ),
          ),

          SizedBox(height: DesignTokens.spacing.md),

          // Header Prompt Text
          Padding(
            padding: EdgeInsets.symmetric(horizontal: DesignTokens.spacing.lg),
            child: LocalizedText(
              _getPromptKey(),
              style: DesignTokens.typography.bodyStrong.copyWith(
                color: tokens.colors.ink,
              ),
            ),
          ),

          SizedBox(height: DesignTokens.spacing.lg),

          // Pin Dots Indicators
          _buildPinIndicators(),

          SizedBox(height: DesignTokens.spacing.md),

          // Error Message Placeholder/Display
          SizedBox(
            height: 24.0,
            child: _errorMessage != null
                ? LocalizedText(
                    _errorMessage!,
                    args: _errorArgs,
                    style: DesignTokens.typography.caption.copyWith(
                      color: tokens.colors.danger,
                      fontWeight: FontWeight.w500,
                    ),
                  )
                : const SizedBox.shrink(),
          ),

          SizedBox(height: DesignTokens.spacing.md),

          // Custom Keyboard Grid
          Padding(
            padding: EdgeInsets.symmetric(horizontal: DesignTokens.spacing.lg),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                _buildKeyRow([1, 2, 3]),
                SizedBox(height: DesignTokens.spacing.xs),
                _buildKeyRow([4, 5, 6]),
                SizedBox(height: DesignTokens.spacing.xs),
                _buildKeyRow([7, 8, 9]),
                SizedBox(height: DesignTokens.spacing.xs),
                _buildKeyRow([null, 0, Icons.backspace_outlined]),
                SizedBox(height: DesignTokens.spacing.md),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
