# 代码 Review 待处理问题汇总

来源：commit `62220a3`（`[Temp] code reivew`）中各源文件旁的 `*.md` review 报告，共 154 条。逐条对照当前代码（`c0105f4` 之后的工作区）核对后：

- 已修复的问题已删除，不再列出；
- 部分修复的问题只保留未修复的部分；
- 核对后认为不成立或不建议处理的，放在文末附录，附一句理由；
- 行号均按当前代码重新标注。

优先级定义：

| 级别 | 含义 |
| --- | --- |
| **P0** | 可能造成资产或数据永久丢失，必须优先修 |
| **P1** | 安全隐患或会让钱包陷入不可用状态，应尽快修 |
| **P2** | 健壮性、用户体验、违反 AGENTS.md 规范，排期修 |
| **P3** | 低风险的设计、性能、可维护性问题 |
| **Nit** | 命名、风格等小问题，顺手改即可 |

---

## P0

### 1. Android 安全存储出错时会静默清空全部数据
- 位置：[secure_storage.dart:31](lib/src/utils/secure_storage.dart:31)
- 问题：`AndroidOptions(resetOnError: true)`。Keystore 解密失败（系统升级、备份恢复、Keystore 损坏）时，`flutter_secure_storage` 会直接删除所有条目，其中包括 `hardware_based_device_secret`。device secret 一旦丢失，PIN 永远无法验证，用户连续失败 3 次后触发整机重置；今后用 `SecretContext` 加密的私钥也将无法解密。
- 建议：改为 `resetOnError: false`，读失败时把错误交给 Rust 层，由业务层提示用户，而不是静默擦除。

---

## P1

### 2. `delete_pin` 先删 device secret 后写数据库，中途失败会锁死钱包
- 位置：[pin/manager.rs:238-251](rust_wallet/src/managers/pin/manager.rs:238)
- 问题：先 `remove_device_secret()`（第 243 行），再把数据库中的 PIN 记录置空（第 247 行）。若数据库写入失败，数据库仍认为有 PIN，但 device secret 已没了，此后所有验证都失败，最终触发整机重置。目前 UI 没有调用 `deletePin`，但 FFI 已经暴露。
- 建议：调换顺序：先写数据库并更新 `secret_context`，成功后再删 device secret。顺序反过来后，删除失败只会留下一个无害的旧 secret（下次 `create` 会复用它）。

### 3. `PinManager` 缺少串行化，并发调用会产生两个不同的 device secret
- 位置：[pin/manager.rs:139-160](rust_wallet/src/managers/pin/manager.rs:139)，以及 `create` / `update_pin` / `verify_pin` / `delete_pin`（第 221-294 行）
- 问题：`device_secret()` 先读后写，中间有 `await`。首次并发调用时，两个协程可能各自生成并写入不同的 secret，后写的覆盖先写的；如果 PIN 是用被覆盖的那个 secret 创建的，就再也验证不了。`create` 的“检查是否已有 PIN → 写入”也有同样的 check-then-act 竞争。目前 UI 有 loading 遮罩挡住了连续点击，但 Rust 层自身没有保证。
- 建议：在 `PinManager` 内放一把 `tokio::sync::Mutex<()>`，所有修改 PIN 状态的方法（包括 `device_secret` 的生成）持锁执行。

### 4. FFI 日志会明文打印 Rust 调用的返回值
- 位置：[ffi_logging_handler.dart:50](lib/src/utils/ffi_logging_handler.dart:50)
- 问题：`Result: $result` 原样输出返回值。目前的返回值还不敏感，但冷钱包接下来会加解密、助记词等接口，返回值一旦是明文秘密就会进日志。`logger` 只在 debug 构建输出，降低了影响，但开发机日志、bug report 截图同样有泄露风险。
- 建议：只打印 `result.runtimeType`，或者做白名单，只打印明确不敏感的返回类型。同一文件第 61-66 行的错误日志也会原样带出 Rust 异常消息，一并检查。

---

## P2

### 5. PIN 在 FFI 边界和 Rust 内部都没有清零
- 位置：[rust/src/api/pin.rs:36](rust/src/api/pin.rs:36)、[pin.rs:48-51](rust/src/api/pin.rs:48)、[pin.rs:71](rust/src/api/pin.rs:71)；[pin/manager.rs:221](rust_wallet/src/managers/pin/manager.rs:221)、[:254](rust_wallet/src/managers/pin/manager.rs:254)、[:280](rust_wallet/src/managers/pin/manager.rs:280)；Dart 侧 [pin_bottom_sheet.dart:71-73](lib/src/widgets/common/pin_bottom_sheet.dart:71)
- 问题：FRB 为 `&[u8]` 分配的 `Vec` 用完不清零；Dart 侧 `_firstPin` / `_oldPin` / `_currentInput` 在成功 `pop` 前也没有 `clear()`。`rust_secret` 内部已全部改用 `Zeroizing`，入口这一段是剩下的缺口。
- 建议：API 层改收 `Vec<u8>`，进入后立即包成 `Zeroizing<Vec<u8>>` 再往下传；Dart 侧在 `pop` 前清空三个列表（Dart 无法保证真正擦除，但能缩短驻留时间）。

### 6. 解密得到的明文没有清零
- 位置：[symmetric.rs:35-45](rust_secret/src/symmetric.rs:35)、[asymmetric.rs:50-65](rust_secret/src/asymmetric.rs:50)、[secret_context.rs:116-122](rust_secret/src/secret_context.rs:116)
- 问题：`SecretContext::decrypt` 返回普通 `Vec<u8>`。它将用于解密助记词或私钥，调用方用完后明文会留在堆上。
- 建议：返回 `Zeroizing<Vec<u8>>`。

### 7. 重置中途失败会让应用停在一半重置的状态
- 位置：[app.rs:128-133](rust_wallet/src/app.rs:128)
- 问题：`storage.clean().await?` 失败时直接返回，数据库不会被重置；反过来，如果 clean 成功而 `db.reset()` 失败，数据库里仍有 PIN，但 device secret 已经没了。手动重置失败时，Dart 侧只记日志（[settings_screen.dart:194-201](lib/src/widgets/settings_screen.dart:194)），用户看不到任何提示。
- 建议：两步都执行，把错误合并后再返回；UI 侧失败时给用户一个可重试的提示。

### 8. `RustLib.init` 失败时应用白屏
- 位置：[main.dart:14](lib/main.dart:14)
- 问题：动态库加载失败或 Rust 侧 panic 时，`runApp` 永远不会执行，用户只看到白屏，也没有日志。
- 建议：`try/catch` 包住，记 `logger.e`，然后 `runApp` 一个最小的错误页面（类似 `_BootstrapErrorScreen`）。

### 9. `RustStreamBuilder` 订阅建立失败时错误无人处理
- 位置：[rust_stream_builder.dart:163-164](lib/src/widgets/common/rust_stream_builder.dart:163)
- 问题：`subscriptionBuilder(...)` 返回的 Future 若失败，会变成未捕获的异步错误，`errorBuilder` 收不到；`onCancel` 里的 `await sub` 会再抛一次。另外，订阅在 `listen` 之前就已启动，存在极小的泄漏窗口。
- 建议：订阅放到 `controller.onListen` 中建立，用 `sub.catchError(controller.addError)` 把错误转进 stream。

### 10. 缺失的文案 id 会永久终止 lookup 流
- 位置：[localization/manager.rs:194-197](rust_wallet/src/managers/localization/manager.rs:194)
- 问题：找不到 id 时 `Throw` 终止整条 Observable。之后即使切换语言也不会再有新值，`LocalizedText` 会一直显示 `RustStreamBuilder` 默认的红字 `Rust Subscription Error: ...`（[rust_stream_builder.dart:110-115](lib/src/widgets/common/rust_stream_builder.dart:110)），这段红字本身也没有本地化。
- 建议：缺失时 `log::error!` 并发出 `text_id` 作为占位，而不是终止流；或者至少让 `LocalizedText` 提供一个不刺眼的兜底 `errorBuilder`。

### 11. Toast 在文案解析失败时永远不消失，弹出时还会先闪一下空白
- 位置：[toast.dart:116-135](lib/src/widgets/common/toast.dart:116)、[toast.dart:201](lib/src/widgets/common/toast.dart:201)
- 问题：消失计时器只在 `onNext` 里启动；`lookUpText` 一旦出错（见第 10 条）或迟迟不返回，Toast 会一直停在屏幕上。文案到达前，Toast 渲染的是 `''`，只看得到图标。
- 建议：在 `initState` 中启动一个与文案无关的兜底计时器；`onTermination` 收到错误时也触发消失。

### 12. 选择模式失败时没有任何用户反馈
- 位置：[onboarding_screen.dart:40-47](lib/src/widgets/onboarding_screen.dart:40)
- 问题：`setAppMode` 失败只记日志，用户点了按钮却没有任何反应。
- 建议：在 `catch` 中显示错误 Toast（需要新增对应的 Fluent 文案 id 和一个错误样式的 Toast）。

### 13. 模式切换动画期间同时存在两个 `MaterialApp`
- 位置：[my_app.dart:82-105](lib/src/widgets/my_app.dart:82)、[my_app.dart:198-213](lib/src/widgets/my_app.dart:198)
- 问题：揭幕动画期间，`Stack` 中同时挂载新旧两个 `MaterialApp`，各有自己的 `Navigator`、`Overlay` 和 `GlobalLoadingOverlay`。目前页面简单，问题不明显；以后加入路由、对话框、焦点等全局状态时容易出现难排查的问题。对整棵 app 做 `ClipPath`（第 205-208 行）在低端机上也比较吃 GPU。
- 建议：保留单一 `MaterialApp`，在其 `builder` 内按 mode 切换 `DesignTheme` 和页面，并在这一层做揭幕动画。

### 14. UI 中仍有大量硬编码的设计参数（违反 AGENTS.md「UI」一节）
颜色已全部改用 token，剩余的是尺寸、间距、圆角、透明度和动效参数：

| 文件 | 位置 | 硬编码值 |
| --- | --- | --- |
| [onboarding_screen.dart](lib/src/widgets/onboarding_screen.dart:113) | 113, 120, 140/167, 164, 196, 204-206, 211, 254, 281, 291, 294, 387-393, 424-432 | `top: 16.0`、`height: 124`、按钮高 `54`、`SizedBox(16/24)`、指示器 `4/8/24`、圆角 `4.0`、`EdgeInsets(14, 8)`、图标 `16`/`56`、`width: 6`、徽章 `120`、描边 `2.0` |
| [pin_bottom_sheet.dart](lib/src/widgets/common/pin_bottom_sheet.dart:278) | 278-279, 291, 314-315, 321, 340-341, 343, 370 | 键位 `68×68`、图标 `24`、圆点 `14×14`、描边 `2.0`、把手 `36×4`、`alpha 0.3`、错误行高 `24` |
| [loading_overlay.dart](lib/src/widgets/common/loading_overlay.dart:48) | 48, 50, 99, 115, 126-131 | 模糊 `sigma 8`、`alpha 0.3`、`Size(60, 60)`、`strokeWidth 4.5`、渐变透明度与 stops |
| [toast.dart](lib/src/widgets/common/toast.dart:179) | 179-180, 184-186, 196 | 边框 `alpha 0.2` / `width 1.0`、阴影 `alpha 0.15` / `blur 12` / `Offset(0, 6)`、图标 `20` |
| [settings_screen.dart](lib/src/widgets/settings_screen.dart:44) | 44, 58, 150, 158 | 图标 `24` / `20` / `28`、`fontSize: 18.0` |
| [language_selection_bottom_sheet.dart](lib/src/widgets/common/language_selection_bottom_sheet.dart:96) | 96-97, 99, 161 | 把手 `36×4`、`alpha 0.3`、图标 `20` |
| [cold_wallet_home.dart](lib/src/widgets/cold_wallet_home.dart:40) / [hot_wallet_home.dart](lib/src/widgets/hot_wallet_home.dart:40) | 40 | 图标 `size: 80` |
| [my_app.dart](lib/src/widgets/my_app.dart:91) | 91 | `fontFamily: 'Inter'`（见第 15 条） |

- 建议：在 [design_tokens.dart](lib/src/utils/design_tokens.dart) 中补充 icon size、控件尺寸、透明度、阴影等 token，再逐处替换。两个 bottom sheet 的拖拽把手可以顺便抽成 `lib/src/widgets/common/` 下的公共组件。

### 15. 字体没有随包打包，且两处配置互相矛盾
- 位置：[design_tokens.dart:180-330](lib/src/utils/design_tokens.dart:180)、[my_app.dart:91](lib/src/widgets/my_app.dart:91)、`pubspec.yaml`（没有 `fonts:` 段）
- 问题：所有 typography token 指定的是 `SF Pro Display/Text`，`ThemeData` 却指定 `Inter`，而这两种字体都没有打包。Android 上全部回退到系统字体，iOS 上只是碰巧用到了系统 SF。
- 建议：确定一种字体并打包进 `pubspec.yaml`（SF Pro 有授权限制，跨平台通常选 Inter），`ThemeData.fontFamily` 改为从 token 读取。

---

## P3

原有 29 条 P3 已逐条评估：其中 13 条已修复并删除；下面 16 条暂不修复，每条注明原因和建议的处理时机。

### Rust
1. **FFI 错误类型被擦除**：[app_mode.rs:42](rust/src/api/app_mode.rs:42)、[localization.rs:36](rust/src/api/localization.rs:36)、[pin.rs:36-73](rust/src/api/pin.rs:36)、[context.rs:146](rust/src/api/context.rs:146) 都返回 `anyhow::Result`，Dart 侧只能拿到字符串；`set_system_languages`（[localization.rs:46](rust/src/api/localization.rs:46)）不返回错误。
   - 暂不修：要先设计一个可镜像到 Dart 的错误 enum，并改动所有 API 和调用方。等 UI 真正需要按错误类型分支时（例如 P2 第 7 条的重置失败提示）再一起做。
2. **每个文案一条 FFI 订阅**：[localization.rs:64-79](rust/src/api/localization.rs:64)。
   - 暂不修：属于架构调整。目前每屏只有十几个文案，开销可以接受；等页面文字明显变多、出现性能问题时再改为整体下发字典。
3. **日志级别写死，早期日志会丢**：[logger.rs:84](rust_wallet/src/logger.rs:84)。
   - 暂不修：release 构建是否需要日志、是否落盘，这个策略还没定。定下来后再一起调整级别和回放。
4. **`write_unique` 先 update 后 insert，两步非原子**：[db.rs:185-214](rust_wallet/src/managers/db.rs:185)。
5. **`set_app_mode` / `set_language` 写库与发事件不在同一临界区**：[app_mode/manager.rs:58-67](rust_wallet/src/managers/app_mode/manager.rs:58)、[localization/manager.rs:134-143](rust_wallet/src/managers/localization/manager.rs:134)。
   - 第 4、5 条暂不修：只有并发调用同一个 setter 时才会出现，而 UI 的调用都是串行的。建议和 P1 第 3 条（给 `PinManager` 加锁）一起，统一设计各 manager 的串行化方式。
6. **数据库存的枚举值与 BCP-47 标签不一致**：[localization/entities.rs:17-30](rust_wallet/src/managers/localization/entities.rs:17)，数据库存 `english` / `chinese`，`Display` 输出 `en-US` / `zh-CN`。
   - 暂不修：功能上没有问题，统一需要做数据迁移，不值得。
7. **解密失败的原因无法区分**：[secret_context.rs:116-122](rust_secret/src/secret_context.rs:116)，所有失败都返回 `None`。
   - 暂不修：PIN 是否正确已经由 `verify_pin` 单独判断，目前没有调用方需要区分。等实现助记词解密时，按调用方的需要设计错误类型。
8. **私钥在栈上多一份拷贝**：[asymmetric.rs:57](rust_secret/src/asymmetric.rs:57) `StaticSecret::from(*other_private_key)`。
   - 暂不修：`x25519-dalek` 只提供按值构造，无法避免这次拷贝。上层传入的已是 `Zeroizing`，剩下的只是这一份栈上临时拷贝。

### Dart
9. **脱敏匹配过宽**：[ffi_logging_handler.dart:14-28](lib/src/utils/ffi_logging_handler.dart:14)。
   - 不修：对钱包来说，多打码是安全的方向；改成精确匹配，以后新增参数名（例如 `mnemonic`、`seedPhrase`）时反而容易漏掉。
10. **`Platform.isIOS` 在 Web 上会抛异常**：[logger.dart:18](lib/src/utils/logger.dart:18)。
    - 不修：应用依赖 `sqflite`，本来就跑不了 Web，`web/` 只是模板留下的目录。是否删除这个目录由产品决定。
11. **安全存储读取未区分错误类型、配置无法注入**：[secure_storage.dart:67](lib/src/utils/secure_storage.dart:67)。
    - 暂不修：错误字符串里已经带有 `FormatException`，排查时足够用；可注入配置等引入 Dart 测试时再做。
12. **`LocalizedText` 首帧空白、不支持 `maxLines` / `overflow`**：[localized_text.dart:30](lib/src/widgets/common/localized_text.dart:30)。
    - 暂不修：用 `textId` 作占位会把 `settings-title` 这类 id 显示给用户，比空白更糟；`maxLines` 等参数在有调用方需要时再加。
13. **`MaterialApp.title` 硬编码**：[my_app.dart:88](lib/src/widgets/my_app.dart:88)。
    - 暂不修：`onGenerateTitle` 是同步的，拿不到 Rust 的异步文案。这个标题只显示在 Android 的任务切换器里，影响很小。
14. **`ComponentTokens` 的 getter 每次调用都新建对象**：[design_tokens.dart:525-718](lib/src/utils/design_tokens.dart:525)。
    - 不修：每次只是几个小对象的分配，量级可以忽略。
15. **token 字段不是编译期常量**：[design_tokens.dart:48-71](lib/src/utils/design_tokens.dart:48)。
    - 暂不修：改成 `static const` 后，所有 `DesignTokens.spacing.md` 写法都要改，改动面大、收益小。
16. **组件 token 重复，且配置不一致**：[design_tokens.dart:525-548](lib/src/utils/design_tokens.dart:525)、[:635-655](lib/src/utils/design_tokens.dart:635)、[:703-709](lib/src/utils/design_tokens.dart:703)。
    - 暂不修：这些 token 是从 DESIGN.md 逐项照搬的，大多还没被使用。等真正用到这些组件时，再对照 DESIGN.md 一起整理。

## Nit

- [rust_stream_builder.dart:93-95](lib/src/widgets/common/rust_stream_builder.dart:93)：`didUpdateWidget` 中的 `setState` 多余，框架随后必定会调用 `build`。
- [language_selection_bottom_sheet.dart:31-32](lib/src/widgets/common/language_selection_bottom_sheet.dart:31) / [pin_bottom_sheet.dart:52-53](lib/src/widgets/common/pin_bottom_sheet.dart:52)：`Radius.circular(DesignTokens.rounded.lg.topLeft.x)` 可以直接写成 `DesignTokens.rounded.lg.topLeft`；自绘的拖拽把手可以改用 `showDragHandle: true`；`Divider` 建议显式设置 `thickness: 1.0`；`buildOptionsList` 是 `build` 内的局部函数，可以提到类级别。
- [cold_wallet_home.dart:25](lib/src/widgets/cold_wallet_home.dart:25) / [hot_wallet_home.dart:25](lib/src/widgets/hot_wallet_home.dart:25)：`MaterialPageRoute` 补上 `<void>`；图标颜色可以改由 `AppBar.actionsIconTheme` 统一提供；直接 `push(SettingsScreen())` 的路由耦合可以等引入路由方案时一并处理。
- [secure_storage.dart:41-94](lib/src/utils/secure_storage.dart:41)：`writer()` / `reader()` / `cleaner()` 返回闭包的工厂写法可以改成普通方法，再传方法引用。
- [error.rs:7-14](rust_wallet/src/error.rs:7)：变体名 `DBError` / `PinError` / `SecureStorageError` 与枚举名重复，按 Rust 惯例应为 `Db` / `Pin` / `SecureStorage`（[db.rs:26-29](rust_wallet/src/managers/db.rs:26) 的 `DBError` / `IOError` 同理）。
- [context.rs:96](rust/src/api/context.rs:96)、[:107](rust/src/api/context.rs:107)：`Box::pin(async { ... })` 与第 85 行的 `async move` 写法不统一。
- `id` 字段可见性与同结构体其他字段不一致：[app_mode/entities.rs:9](rust_wallet/src/managers/app_mode/entities.rs:9)、[localization/entities.rs:10](rust_wallet/src/managers/localization/entities.rs:10)、[pin/entities.rs:9](rust_wallet/src/managers/pin/entities.rs:9)。
- [pin/mod.rs:5](rust_wallet/src/managers/pin/mod.rs:5)：`pub(crate) use entities::*` 把 `Entity` / `Model` / `ActiveModel` 等通用名称导出到 `pin` 模块，容易冲突。
- [secure_storage.rs:24-37](rust_wallet/src/managers/secure_storage.rs:24)：`write(key, None)` 兼做删除，语义不直观，可以拆出 `delete`；`key: String` 可以考虑改成 `&str`；Mock 没有模拟 `clean` 失败的能力，`clean` 的失败分支因此测不到（第 176-179 行）。
- [pin/manager.rs:175, 184, 198](rust_wallet/src/managers/pin/manager.rs:175)：失败计数用 `vec![n]` / `pop()` 存取；`delete_pin` 时计数被写成 `[0]` 而不是删除键。
- [nonce.rs:8](rust_secret/src/nonce.rs:8)：局部变量名 `key` 应为 `nonce`。
- [rust_secret/src/lib.rs:29-31](rust_secret/src/lib.rs:29)：`KEY_LENGTH_16` / `KEY_LENGTH_32` 的名字只体现了长度，没有体现用途（例如 `SALT_LEN` / `KEY_LEN`）。
- [localization.rs:46](rust/src/api/localization.rs:46)：`set_system_languages` 内部没有异步操作，可以标成 `#[frb(sync)]`。
- [bridge_helper.rs:108](rust/src/utils/bridge_helper.rs:108)：`tokio::spawn` 要求调用方处于 tokio 上下文中（目前调用方都是 FRB 的 async 函数，没有问题），建议在注释里写明这个约束。

---

## 附录：核对后不成立或不建议处理的条目

| 原条目 | 理由 |
| --- | --- |
| `main.dart` 中 `import 'dart:async'` 未使用 | `flutter analyze` 未报告，无需处理 |
| `logger.dart` 的 `switch` 缺少 `default` | Dart 3 对 enum 做穷尽性检查，新增枚举值会直接编译失败，加 `default` 反而会丢掉这层保护 |
| `app_context.dart` 中的 `requireValue` 会崩溃 | 只在 `MyApp` 的 `data:` 分支下使用，doc 注释已写明这一约束 |
| `cold/hot_wallet_home` 静态访问 `DesignTokens.spacing` | spacing、圆角、字体按设计就是与 mode 无关的静态 token |
| `design_tokens.dart` 中 `md = 17` 不符合 8px 网格 | 与 DESIGN.md 一致（`md: 17px`），“8px 网格”的注释已删除 |
| `my_app.dart` 存在 GlobalKey 重复的风险 | 动画中新旧两个 mode 必然不同，同一个 key 不会同时挂载两次 |
| `my_app.dart` 的错误路径缺少日志 | `initAppContext` 已记录错误；`appModeStream` 的错误类型是 `BridgeNever`，不可能出错 |
| `my_app.dart` 的启动错误页没有国际化 | 此时 Rust 未启动，无法取得文案，代码注释已说明 |
| `app_mode_stream` / `has_pin_stream` 的 `async` 多余 | 内部的 `tokio::spawn` 需要 tokio 上下文，FRB 只有 async 函数才运行在 tokio 运行时上，去掉 `async` 会 panic |
| `localization.rs` 镜像枚举有维护风险 | 两边不一致时 FRB 生成的代码会编译失败，有编译期保护 |
| `look_up_text` 的终止语义不清晰 | `None` 表示正常结束、`Some` 表示出错，语义明确 |
| `never.rs` 缺少 `Display` / `Error`，可见性应为 `pub` | 它只作为 FRB 的占位错误类型，没有需要这些 trait 的场景 |
| `nonce.rs` 的 `use rand::Rng` 是无用导入 | 项目使用 rand 0.10，`RngCore` 已更名为 `Rng`，`fill_bytes` 正来自它 |
| `nonce.rs` 大 `N` 会导致栈溢出 | 函数为 `pub(crate)`，只用于 12/16/32 字节 |
| `pin_key.rs` 字节拼接可能碰撞 | 同一设备的 device secret 固定为 32 字节，拼接边界不会移动 |
| `symmetric.rs` 的 `EncryptedData` 字段应为 `pub(crate)` | crate 内没有需要直接访问字段的地方 |
| `app_mode/entities.rs` 字符串列未限制长度 | SQLite 不按声明长度存储，限制长度没有收益 |
| `app_mode/manager.rs` 频繁 clone `BehaviorSubject` | `Shared` 模式下 clone 只是一次 Arc 计数增加 |
| `db.rs` 中 `DBManager` clone 后收不到重置通知 | `Shared` subject 的 clone 共享同一批订阅者 |
| `db.rs` 的 `find_by_id(0)` 硬编码 | 单行表约定 `id = 0`，已写入 `Repository` 的文档 |
| `pin/entities.rs` 的 `secret_context_data` 需要 Zeroize | 存的是加密后的数据，不含明文秘密 |
| `pin/entities.rs` 缺少审计时间戳 | 属于功能需求，不是缺陷 |
| `app_mode/entities.rs` 中 `#[sea_orm::model]` 与 `DeriveEntityModel` 重复 | 未核实 sea-orm 2.0 宏的展开行为，暂不改动；如需清理，删掉后跑 `cargo test` 验证即可 |
