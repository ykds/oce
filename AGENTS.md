# OCE 项目协作约定

OCE 是使用 Rust 2024、eframe 和 wgpu 的桌面数据库工具。行为和验收步骤见 `README.md`，涉及界面交互时参考 `DESIGN.md`。本文件适用于整个项目。

## 平台范围

| 平台 | Rust target | 要求 |
| --- | --- | --- |
| macOS Apple Silicon | `aarch64-apple-darwin` | 现有回归基线，保留原有行为和构建入口 |
| macOS Intel | `x86_64-apple-darwin` | 新增目标，复用 macOS 实现，单独验证架构和产物 |
| Windows x64 | `x86_64-pc-windows-msvc` | 新增目标，默认使用 MSVC 工具链 |

新增目标列入计划不代表已通过验收。后续已验收的平台同样纳入回归基线。

## 适配方式

- 同一份源码维护查询、分页、连接、配置格式、MCP 协议与授权逻辑。平台差异放在靠近系统调用的模块中，调用方使用一致的接口和错误语义。
- 修改共享逻辑前，先明确受影响的行为，在现有平台记录基线。缺少覆盖时优先补回归测试。先提取原有实现并验证行为不变，再添加新实现，避免混入无关重构。
- 用 `#[cfg(target_os = "macos")]` 和 `#[cfg(target_os = "windows")]` 隔离专属模块、导入和系统调用。只有确有 CPU 差异时才使用 `target_arch`。不要将 macOS 等同于 ARM64，或将 x86_64 等同于 Windows。
- 在 `Cargo.toml` 按目标限定平台专属依赖。在 `build.rs` 读取 `CARGO_CFG_TARGET_OS` 等目标信息，避免用宿主机的 `cfg!` 判断交叉编译目标。仅为 macOS 编译 `src/menu.m`、链接 Carbon 和 AppKit。
- 保持默认构建和 `mirror` 测试构建的边界。不得用空实现、静默成功或关闭测试掩盖缺失功能。平台暂不支持某项能力时，明确告知用户并记录差异。

## 重点保护的行为

- 保留 macOS 的配置目录、`profiles.json` 兼容性、`password.key` 和旧版钥匙串清理的确认流程。验证升级后能读取原有配置，保存失败时不丢失原数据。
- 移植文件权限和 MCP 本地通信时，保持当前用户访问限制、凭据目录保护和数据库授权边界。Windows 需验证访问控制和未授权访问被拒绝的路径。保护措施失败时不得回退到明文或放宽权限。
- 路径使用 `Path` 和 `PathBuf`，启动外部程序时分别传递参数。覆盖带空格和中文的路径，检查 MCP 客户端发现、注册与移除，保留其他应用的配置。
- 区分关闭窗口、转入后台和退出应用。涉及原生集成时，验证菜单栏或托盘、全局快捷键、快捷窗口焦点、退出时资源释放，以及卸载对当前副本和共享数据的处理范围。

## 验证与交付

每次修改完成后都要重新打包，验证通过后再覆盖同一目标、同一格式的旧包，只保留最新版。macOS 本机每次都要生成 `dist/OCE.app` 和 `dist/OCE.dmg`，不按功能或日期另存副本。

macOS 本机默认用 `codesign --force --sign -` 做 ad-hoc 临时签名，无需 Apple 签名证书。依次执行 `bash packaging/build.sh` 和 `bash packaging/dmg.sh`，严格校验签名、应用标识、资源和挂载后的镜像内容。验证通过后覆盖旧包，已有同架构 DMG 硬链接同步更新。仅在用户明确要求正式签名时指定 `OCE_SIGN_IDENTITY`，正式签名失败时不得自动降级。

按改动范围选择检查。使用项目内 Rust 工具链时，在项目根目录的 macOS 终端执行以下命令设置当前会话。

```sh
export CARGO_HOME="$PWD/.tools/cargo" RUSTUP_HOME="$PWD/.tools/rustup" PATH="$PWD/.tools/cargo/bin:$PATH"
```

1. 修改共享代码、依赖或构建逻辑时，在现有平台运行 `cargo test --locked` 和 `cargo build --locked --features mirror`。对受影响目标执行 `cargo check --locked --target <target>`，在对应系统构建默认版本并运行测试。单平台修改也要检查条件编译是否影响其他目标。
2. 界面和 MCP 改动按 `README.md` 的「构建与验收」选择相关用例。使用隔离目录、模拟服务和测试凭据，避免改写真实配置或触发真实卸载。原生菜单、快捷键和文件权限还需在目标系统实测。
3. 构建和打包改动需检查最终二进制的架构、资源、启动及退出。保留 macOS 的 `packaging/build.sh` 和 `packaging/dmg.sh` 入口，区分各目标输出，避免互相覆盖。分别记录 Intel Mac 原生运行和 Rosetta 转译结果。
4. 交付时按平台区分静态检查、编译链接、测试、实际运行和打包结果。注明未验证项及原因。发现已有平台回归时，先修复并复测，再将适配标为完成。
