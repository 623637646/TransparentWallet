import 'package:material_ui/material_ui.dart';

import 'rust_stream_builder.dart';

/// A [Text] whose content is resolved from the Fluent `textId` and re-renders
/// when the language changes. All user-visible text must use this widget.
///
/// ```dart
/// LocalizedText('settings-title', style: DesignTokens.typography.bodyStrong);
/// LocalizedText('pin-incorrect', args: {'attempts': '2'});
/// ```
class LocalizedText extends StatelessWidget {
  final String textId;
  final TextStyle? style;
  final TextAlign? textAlign;
  final Map<String, String>? args;

  const LocalizedText(
    this.textId, {
    super.key,
    this.style,
    this.textAlign,
    this.args,
  });

  @override
  Widget build(BuildContext context) {
    return RustStreamBuilder<String, String>(
      keys: [textId, args],
      initialData: '',
      subscriptionBuilder: (rustContext, onNext, onTermination) {
        return rustContext.lookUpText(
          textId: textId,
          args: args,
          onNext: onNext,
          onTermination: onTermination,
        );
      },
      builder: (context, text) {
        return Text(text, style: style, textAlign: textAlign);
      },
    );
  }
}
