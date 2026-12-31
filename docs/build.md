# 构建与验收

[返回首页](../README.md) · [Windows 指南](../WINDOWS.md)

本页的命令在 macOS 项目根目录执行。

## macOS 构建

当前验证平台为 **macOS · Apple Silicon**。请先安装 Xcode Command Line Tools 和支持 Rust 2024 的稳定版 Rust 工具链。首次构建需要下载 Cargo 依赖。本机打包默认使用 `codesign --force --sign -` 临时签名，无需 Apple 签名证书。重新打包后，钥匙串可能要求重新授权。

```sh
git clone https://github.com/ykds/oce.git
cd oce
bash packaging/build.sh
open dist/OCE.app
```

仓库只提供源码和构建所需资源。应用构建完成后，可在 Finder 中直接打开，也可以运行 `bash packaging/dmg.sh` 生成 `dist/OCE.dmg`。构建脚本不执行 Apple 公证。

需要正式签名时，用 `OCE_SIGN_IDENTITY=证书的40位指纹 bash packaging/build.sh` 明确指定有效的 Apple Development 或 Developer ID Application 身份。正式签名失败时停止打包。已有正式签名的应用仍须满足原有更新签名要求。使用菜单栏或注册 MCP 客户端前，建议将打包后的应用放到固定位置。

## 测试与验收

在项目根目录运行 `cargo test --locked`。界面验收另需 Node.js、Playwright 和 Google Chrome。使用 `cargo build --locked --features mirror` 构建测试版本，测试数据和截图写入 `.tools/`。

### MCP 与界面回归

在隔离的 mirror 目录运行以下用例，分别检查快捷查询和工作台。首次输入 `WHERE ti` 应显示 `time`，按 Tab 只补全字段，点击执行或按回车后才发送用户查询。两个用例均使用本地 TDengine 模拟服务。

```sh
TD_CHECK=1 COLUMN_CHECK=1 node tests/ui.cjs 210,145 quick-preview 88,44 fixture tab enter
TD_CHECK=1 COLUMN_CHECK=1 node tests/ui.cjs 210,145 702,429 move:1135,78 477,160 fixture tab 1135,78
```

用 ClickHouse 模拟服务验证 JOIN 别名只读取对应表的字段，用 PostgreSQL 模拟服务验证指定 Schema 和表别名。

```sh
COLUMN_CHECK=1 node tests/ui.cjs 210,145 quick-preview 88,44 fixture tab enter
OCE_SCHEMA_FIXTURE=1 COLUMN_CHECK=1 node tests/ui.cjs 210,145 702,429 move:1135,78 477,160 fixture tab 1135,78
```

安装与卸载验收在构建 mirror 后执行 `MCP_INSTALL_CHECK=1 node tests/ui.cjs 210,112 55,758 213,528 398,383 398,424 398,465 799,514 799,514 55,758 213,528 398,424 799,514 398,383 398,465 799,514 799,514`。将 `MCP_INSTALL_CHECK=1` 改为 `MCP_INSTALL_CHECK=workspace` 可在新的空测试目录验证注册前后工作区模式保持不变。测试使用独立的 `.tools/sandbox/agents`，通过 Codex CLI 验证注册信息，并检查其他客户端的配置文件。

MCP 权限验收在独立的 mirror 测试目录运行。测试会写入模拟的旧版权限文件。先核对不改动保存、查看详情、仅关闭建删库、重启、恢复默认与确认前后的工具及实际请求，再分别验证旧版只开结构化新增、结构化 DDL、原生 SQL 结构变更、MongoDB 原生写入的兼容性。

```sh
MCP_CHECK=groups node tests/ui.cjs 210,145 55,758 212,492 805,646 55,758 212,492 827,240 escape 394,458 805,646 restart 210,145 55,758 212,492 815,144 805,646 693,550 805,646 768,550 restart 210,145
for mode in permissions ddl sql mongo; do
  OCE_TEST_DARK=1 MCP_CHECK="$mode" node tests/ui.cjs 210,145 restart 210,145 restart 210,145 restart 210,145
done
```

以上使用 ClickHouse 模拟服务，检查请求、工具发现与拒绝路径。真实命令另见隔离测试 `live_native_sql` 和 `live_native_mongo`。

TDengine 目录分页验收使用 `TD_CHECK=1 TD_CATALOG_CHECK=1 node tests/ui.cjs 210,145 1010,205 1010,205`，确认先验证连接并读取超级表，点击「加载普通表和子表」后才请求首批 200 张表，再点「加载更多」读取下一批。

在隔离的 mirror 目录运行 `TD_CHECK=1 TD_SAVE_CHECK=delay node tests/ui.cjs 247,145 811,615 750,428 470,159 sql-input 1135,78`，验证「保存并连接」不等待目录返回即可执行 SQL。改用 `TD_SAVE_CHECK=error` 验证目录返回 503 后仍能查询。

MCP 验收使用 `cargo test --locked --offline` 的本地 MongoDB 模拟服务，并在构建 mirror 后运行 `MCP_CHECK=1 TD_CHECK=1 node tests/ui.cjs 210,145 210,145`。两者都需要本机回环端口权限。

运行 `bash tests/signing.sh` 检查临时签名、正式签名选择和更新校验。运行 `bash packaging/build.sh` 构建本机应用，再运行 `bash packaging/dmg.sh` 生成并验证带有 Finder 文件图标和挂载卷图标的 `dist/OCE.dmg`。如使用本项目内工具链，可在当前终端执行

```sh
export CARGO_HOME="$PWD/.tools/cargo" RUSTUP_HOME="$PWD/.tools/rustup" PATH="$PWD/.tools/cargo/bin:$PATH"
cargo test --locked
cargo build --locked --features mirror
QUICK_FAVORITES=1 node tests/ui.cjs 210,112 quick-preview 88,44 475,33 escape find-query enter enter
OCE_TEST_DARK=1 OCE_MONGO_FIXTURE=1 QUICK_FAVORITES=1 node tests/ui.cjs 210,112 quick-preview 88,44 475,33 338,74 enter
SAVE_ONLY_CHECK=1 node tests/ui.cjs 210,31 716,608 restart
GROUP_CHECK=1 MULTI=1 node tests/ui.cjs 90,106 210,156 90,106 90,106 247,156 535,315 fixture 716,608
OCE_MONGO_FIXTURE=1 BLANK=1 MONGO_INPUT_CHECK=1 TARGETS=-,analytics node tests/ui.cjs 210,112 quick-preview 88,44 86,205 escape quick-preview 88,44
FAIL_SWITCH=1 TARGETS=default,default,analytics,default node tests/ui.cjs 210,112 quick-preview 88,44 80,248 86,205 escape sql-input enter
CHECK_TITLEBAR=1 BLANK=1 TARGETS=-,analytics,analytics,analytics,default,default node tests/ui.cjs 210,112 quick-preview 88,44 86,205 sql-input enter 80,248 82,172 enter
BLANK=1 TARGETS=-,analytics node tests/ui.cjs 210,112 double:80,347 quick-preview
GLASS_CHECK=1 OCE_SCHEMA_FIXTURE=1 MULTI=1 REPLACE_CHECK=1 TARGETS=app,analytics,analytics,analytics node tests/ui.cjs 90,106 210,156 210,306 quick-preview move:88,105 move:1,1 88,103 sql-input enter sql-next enter 270,317 270,317 516,248
OCE_SCHEMA_FIXTURE=1 QUICK_CHECK=1 node tests/ui.cjs 210,112 menu-quick outside hotkey native-enter native-text outside-editor hotkey native-enter native-esc menu-quick outside
OCE_SCHEMA_FIXTURE=1 PAGE_CHECK=1 CHECK=1 node tests/ui.cjs 210,112 double:90,391 1135,78 642,372 530,372
OCE_MONGO_FIXTURE=1 PAGE_CHECK=1 node tests/ui.cjs 210,112 double:80,334 1135,78 642,372 530,372
OCE_MONGO_FIXTURE=1 FAVORITES_CHECK=1 node tests/ui.cjs 210,112 double:80,334 save-query enter save-as enter restart find-query enter double:70,273 right:70,240
OCE_MONGO_FIXTURE=1 MONGO_CHECK=1 node tests/ui.cjs 210,112 double:80,334 1135,78 352,529 352,529 326,419 326,419 scroll
WIDE=1 node tests/ui.cjs 210,112 double:80,334 1135,78 resize-column
EDIT_CHECK=1 OCE_MONGO_FIXTURE=1 node tests/ui.cjs 210,112 double:80,334 1135,78 double:460,441 invalid 785,319 1158,372 escape 1091,373 744,430
EDIT_CHECK=1 PAGE_CHECK=1 node tests/ui.cjs 210,112 double:80,334 1135,78 double:845,443 invalid 785,319 1158,372 escape 1091,373 744,430
SHORTCUT_CHECK=1 CHECK_TITLEBAR=1 node tests/ui.cjs 55,758 drag-dark drag-light 225,580 183,580 move:320,500 195,665 chord-8 chord-K restart hotkey outside 55,758 129,666 escape hotkey outside
MOVE_CHECK=1 GLASS_CHECK=1 DRAWER_CHECK=1 BACKGROUND=1 QUICK_CHECK=1 OCE_SCHEMA_FIXTURE=1 node tests/ui.cjs 210,112 close-window 640,442 hidden hotkey hidden native-enter native-text native-enter menu-main menu-quick menu-exit escape
BLANK=1 TARGETS=-,analytics,analytics,analytics,default,default CHECK=1 node tests/ui.cjs 210,112 80,311 double:80,343 double:80,331 1135,78 80,257 double:80,331 double:80,363 1135,78
AUTH=1 MODE=keychain LONG_DB=1 REMEMBER=yes EXPECT=11 node tests/ui.cjs 210,112 fixture enter restart 210,112 54,758 218,585 65,713 escape 248,115
```

Playwright 验收需要 Node 可找到 playwright 模块并安装 Chrome。仅测试版使用 .tools 目录内的截图和指针事件文件交换。模拟 ClickHouse 返回表名和预览结果，检查渲染变化和请求，截图由人工复核。测试版请勿输入真实凭据。

多节点界面回归可执行 `NODE_CHECK=paste node tests/ui.cjs 210,31 530,232 446,385 paste-nodes 807,667`。执行 `NODE_CHECK=existing MCP_CHECK=1 TD_CHECK=1 node tests/ui.cjs 210,145 210,145` 验证首节点离线时的 MCP 查询。

真实集成测试使用 Docker，设置 TD_PASS 为临时容器的默认测试密码后执行 `bash tests/live.sh`。脚本只应在本机隔离测试环境运行。已验证 PostgreSQL 16、ClickHouse 24、MongoDB 7 空集合查询及聚合、TDengine 3.0.5.0 和 3.4.2.2.community 的 REST 和 WebSocket 版本查询。PG 和 CH 百万行生成查询验证达到预览上限后截断，未测完整导出和大查询内存峰值。

## 图标

应用图标的矢量源文件是 [oce.svg](../assets/oce.svg)。修改后在装有 librsvg 的 Mac 上运行 `bash packaging/icons.sh`，再执行打包脚本。构建使用项目自带的 PNG 和 ICNS，应用运行时不下载图片。

数据库图标只用于标识对应的连接类型，来自 [PostgreSQL](https://www.postgresql.org/media/img/about/press/elephant.png)、[ClickHouse](https://clickhouse.com/favicon.ico)、[MongoDB](https://www.mongodb.com/favicon.ico) 和 [TDengine 官网](https://tdengine.com/) 的[站点图标](https://eujqw4hwudm.exactdn.com/wp-content/uploads/favicon.ico)。
