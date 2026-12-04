# TODO

## 机密存储安全模型

来源：2026-12-04 对 `rust_secret` 的安全审查。

### 现状

`SecretContext`（X25519 密钥对）存放在 SQLite。私钥用 `Argon2id(PIN ‖ device_secret)` 派生的密钥做 AES-256-GCM 加密。`device_secret` 是 32 字节随机数，存在 `flutter_secure_storage`。公钥用以 `device_secret` 为密钥的 HMAC 防篡改。

| 泄露了什么 | 结果 | 原因 |
|---|---|---|
| 只有数据库 | 安全 | 没有 `device_secret`，派生不出密钥 |
| 只有 secure storage | 安全 | 加密的私钥在数据库里 |
| 两者都泄露 | **不安全** | 只剩 6 位数字 PIN（100 万种）。离线穷举不受"错 3 次重置"限制，Argon2id 只是让每次尝试变慢，估计单机几分钟到一小时就能跑完（未实测） |

公钥 HMAC 在两者都泄露时同样失效：攻击者拿到 `device_secret` 就能伪造合法的 HMAC。

另外，`SecretContext::encrypt` / `decrypt` 目前没有任何调用方，也就是说还没有任何助记词或私钥真正被加密保存。

### 待决策

- [ ] **威胁模型**：数据库和 secure storage 同时泄露时，是否要求助记词和私钥仍然安全。若要求，可选：
  - 硬件绑定的不可导出密钥（推荐），见下文[方案：硬件绑定密钥](#方案硬件绑定密钥)。
  - 提高 PIN 熵：改为高强度口令（例如 12 位以上字母数字），代价是用户体验变差。
- [ ] **App PIN 去留**（仅在采用硬件绑定时）：
  - A（推荐）：去掉 App PIN，统一用系统锁屏验证。最简单，也最安全。
  - B：保留 App PIN 作为界面层门槛，读机密时再走一次系统验证。用户要验证两次，而多出的这道门不增加任何密码学保护。
- [ ] **"不输 PIN 也能加密写入"是否是真实需求**：这是保留 X25519 公钥加密的唯一理由。若不需要，非对称层可以去掉。

### 方案：硬件绑定密钥

#### 原理

密钥生成在 Secure Enclave（iOS）或 StrongBox / TEE（Android）里，不可导出，所以即使导出了存储也拿不到密钥，也就没法离线穷举。但硬件只校验并限速**系统锁屏凭据**（设备密码、Face ID、指纹），没有公开接口能让硬件去限速 App 自定义的 PIN。所以机密必须由系统锁屏验证来解锁，App PIN 在这里不起作用。

#### 平台能力

项目已在用的 `flutter_secure_storage` 11.2.0（`flutter_secure_storage_darwin` 0.4.3）已经支持这个方案，不用写原生代码。以下已对照本机源码核实。

- **iOS**
  - `accessControlFlags: [AccessControlFlag.userPresence]`：读 Keychain 条目前必须通过 Face ID 或设备密码验证，由 Secure Enclave 执行。
  - `accessibility: KeychainAccessibility.passcode`（即 `WhenPasscodeSetThisDeviceOnly`）：数据只存在本机，不进备份；关闭设备密码时会被删除。
  - `useSecureEnclave` 不需要开：它额外套一层 P-256 ECIES 加密，失败时会悄悄退回普通读取而不报错。只设上面两项就已经是硬件绑定。
- **Android**
  - `keyCipherAlgorithm: KeyCipherAlgorithm.AES_GCM_NoPadding`：在 Keystore 里生成要求强生物识别或设备凭据才能使用的密钥。设备支持时放进 StrongBox，否则用 TEE，并设置了 `setUnlockedDeviceRequired(true)`。设备凭据的尝试次数由 Gatekeeper 在 TEE 或安全芯片里限制。
  - `enforceBiometrics: true`：必须打开，否则在没设锁屏的设备上会悄悄生成一个不需要验证的密钥。
  - `requireBiometricsPerOperation: true`：签名等敏感操作每次都要求验证。不开的话，插件验证一次后会在整个进程生命周期内缓存解密器。

现有配置（[secure_storage.dart](lib/src/utils/secure_storage.dart)）一项都没用上：iOS 是 `accessControlFlags: []`，Android 用 RSA 包装密钥，都不要求用户验证。

#### 实施步骤

粗估总共 3–5 人天，大头在交互流程和真机测试，不在加密代码。

- [ ] **拆分存储实例**（约 1 天）：失败计数、状态标记这类普通数据放在不弹验证的实例，助记词等机密放在需要验证的实例。相应扩展 Rust 侧的 `SecureStorage` trait、[context.rs](rust/src/api/context.rs) 和 `WalletApp` 初始化。
- [ ] **调整插件参数**（约半天）：按上文[平台能力](#平台能力)配置，并把 `resetOnError` 改为 `false`。
- [ ] **精简 `rust_secret` 和 `PinManager`**（约 1 天）：删除 Argon2、`device_secret` 和公钥 HMAC，机密直接存进需要验证的存储实例。
- [ ] **交互流程**（1–2 天）：引导时检测并强制设置锁屏密码；接入系统验证弹窗；处理验证取消、失败和密钥失效；各语言文案。
- [ ] **真机测试**（约 1 天）：iOS 和 Android 都要在真机上测。模拟器里没有真正的 Secure Enclave 或 StrongBox，Android 模拟器的 Keystore 是软件实现。

#### 风险

- **设备必须设置锁屏密码**，机密的安全性最终取决于这个密码的强度。冷钱包所在设备应设置强密码。
- **密钥失效会导致数据丢失**：插件在 Android 上写死了 `setInvalidatedByBiometricEnrollment(true)`，新录一个指纹就可能让密钥失效；iOS 用 `biometryCurrentSet` 时也一样。现有的 `resetOnError: true` 还会把数据悄悄清空。助记词本来就要求用户离线备份，所以这个风险可以接受，但界面必须明确提示"密钥已失效，请用备份恢复"。iOS 应使用 `userPresence` 而不是 `biometryCurrentSet`。
