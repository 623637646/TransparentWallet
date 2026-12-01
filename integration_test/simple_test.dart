// Placeholder integration test. The Rust core requires a real device or
// simulator; end-to-end coverage is not implemented yet. Run with:
//
//   flutter test integration_test/simple_test.dart -d <device>
//
// import 'package:flutter_test/flutter_test.dart';
// import 'package:janus_wallet/main.dart';
// import 'package:janus_wallet/src/rust/frb_generated.dart';
// import 'package:integration_test/integration_test.dart';

// void main() {
//   IntegrationTestWidgetsFlutterBinding.ensureInitialized();
//   setUpAll(() async => await RustLib.init());
//   testWidgets('Can call rust function', (WidgetTester tester) async {
//     await tester.pumpWidget(const MyApp());
//     expect(find.textContaining('Result: `Hello, Tom!`'), findsOneWidget);
//   });
// }
