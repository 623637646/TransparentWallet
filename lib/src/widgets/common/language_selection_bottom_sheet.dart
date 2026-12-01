import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../rust/api/localization.dart';
import '../../rust/utils/never.dart';
import '../../utils/app_context.dart';
import '../../utils/design_tokens.dart';
import '../../utils/logger.dart';
import 'localized_text.dart';
import 'rust_stream_builder.dart';

/// Modal sheet to pick "System", English or 简体中文; persists via
/// `Context.setLanguage` and closes itself.
///
/// ```dart
/// onTap: () => LanguageSelectionBottomSheet.show(context),
/// ```
class LanguageSelectionBottomSheet extends ConsumerWidget {
  const LanguageSelectionBottomSheet({super.key});

  /// Opens the sheet; completes when it is dismissed.
  static Future<void> show(BuildContext context) {
    final tokens = DesignTheme.of(context);
    return showModalBottomSheet<void>(
      context: context,
      backgroundColor: tokens.colors.canvasParchment,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.only(
          topLeft: Radius.circular(DesignTokens.rounded.lg.topLeft.x),
          topRight: Radius.circular(DesignTokens.rounded.lg.topRight.x),
        ),
      ),
      builder: (context) => const LanguageSelectionBottomSheet(),
    );
  }

  Future<void> _selectLanguage(
    BuildContext context,
    WidgetRef ref,
    Language? language,
  ) async {
    try {
      final appContext = ref.appContext;
      await appContext.setLanguage(language: language);
    } catch (error, stackTrace) {
      logger.e('Failed to set language', error: error, stackTrace: stackTrace);
    }
    if (context.mounted) {
      Navigator.of(context).pop();
    }
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final tokens = DesignTheme.of(context);

    // `null` means "follow the system", so while the stream has not delivered
    // yet ([loaded] false) no option may be shown as selected.
    Widget buildOptionsList(Language? selectedLang, {bool loaded = true}) {
      return Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          _buildOption(
            context,
            titleKey: 'language-option-system',
            isSelected: loaded && selectedLang == null,
            onTap: () => _selectLanguage(context, ref, null),
          ),
          Divider(color: tokens.colors.dividerSoft, height: 1.0),
          _buildOption(
            context,
            titleKey: 'language-option-en',
            isSelected: selectedLang == Language.english,
            onTap: () => _selectLanguage(context, ref, Language.english),
          ),
          Divider(color: tokens.colors.dividerSoft, height: 1.0),
          _buildOption(
            context,
            titleKey: 'language-option-zh',
            isSelected: selectedLang == Language.chinese,
            onTap: () => _selectLanguage(context, ref, Language.chinese),
          ),
        ],
      );
    }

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

          // Header
          Padding(
            padding: EdgeInsets.symmetric(
              vertical: DesignTokens.spacing.sm,
              horizontal: DesignTokens.spacing.lg,
            ),
            child: LocalizedText(
              'language-selection-title',
              style: DesignTokens.typography.bodyStrong.copyWith(
                color: tokens.colors.ink,
              ),
            ),
          ),

          Divider(color: tokens.colors.dividerSoft, height: 1.0),

          // Options StreamBuilder
          RustStreamBuilder<Language?, BridgeNever>(
            subscriptionBuilder: (rustContext, onNext, onTermination) =>
                rustContext.languageStream(
                  onNext: onNext,
                  onTermination: onTermination,
                ),
            loadingBuilder: (context) => buildOptionsList(null, loaded: false),
            builder: (context, selectedLang) => buildOptionsList(selectedLang),
          ),
        ],
      ),
    );
  }

  Widget _buildOption(
    BuildContext context, {
    required String titleKey,
    required bool isSelected,
    required VoidCallback onTap,
  }) {
    final tokens = DesignTheme.of(context);

    return InkWell(
      onTap: onTap,
      child: Padding(
        padding: EdgeInsets.symmetric(
          vertical: DesignTokens.spacing.md,
          horizontal: DesignTokens.spacing.lg,
        ),
        child: Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            LocalizedText(
              titleKey,
              style: DesignTokens.typography.body.copyWith(
                color: isSelected ? tokens.colors.primary : tokens.colors.ink,
                fontWeight: isSelected ? FontWeight.w600 : FontWeight.w400,
              ),
            ),
            if (isSelected)
              Icon(Icons.check, color: tokens.colors.primary, size: 20.0),
          ],
        ),
      ),
    );
  }
}
