<p align="center">
  <img src="assets/oce.png" width="88" height="88" alt="OCE 应用图标">
</p>

# OCE

OCE 是一款数据库桌面客户端，使用 Rust、egui 和 wgpu 构建。你可以在工作台浏览表、编辑查询和查看结果，也可以在其他应用里按 **⌃⌥⌘J** 唤起快捷窗口，直接查询已连接的数据库。

[从源码构建](#从源码构建) · [第一次查询](#第一次查询) · [快捷查询](#快捷查询和后台运行) · [收藏查询](#收藏查询) · [结果编辑](#结果编辑) · [MCP](#mcp-查询与写入) · [使用边界](#使用边界) · [构建与验收](#构建与验收)

| 数据库 | 连接方式 | 查询与浏览 |
| --- | --- | --- |
| <img src="assets/pg.png" width="18" alt=""> PostgreSQL | PostgreSQL 协议 | 按 Schema 浏览表，查看字段，执行 SQL |
| <img src="assets/ch.png" width="18" alt=""> ClickHouse | HTTP / HTTPS | 查询表和字段，浏览宽表，配置多个节点 |
| <img src="assets/mongo.png" width="18" alt=""> MongoDB | MongoDB Rust 驱动 | 使用 Extended JSON 筛选或聚合，展开嵌套文档，查看 BSON 类型 |
| <img src="assets/td.png" width="18" alt=""> TDengine | taosAdapter WebSocket / REST | 查询时序数据，浏览表结构 |

## 从源码构建

Windows x64 适配待原生验收。按 [Windows 构建与验收](WINDOWS.md) 准备 MSVC 环境后，运行 `packaging\windows.cmd`。Windows 默认全局快捷键为 **Ctrl+Alt+J**。下文的菜单栏、快捷键符号、配置目录和打包操作以 macOS 为准。

当前验证平台为 **macOS · Apple Silicon**。请先安装 Xcode Command Line Tools 和支持 Rust 2024 的稳定版 Rust 工具链。首次构建需要下载 Cargo 依赖。打包前用 `security find-identity -v -p codesigning` 确认本机钥匙串有有效的 Apple Development 或 Developer ID Application 证书和配套私钥。未配置签名时可用 `cargo run --locked` 开发调试。

```sh
git clone https://github.com/ykds/oce.git
cd oce
bash packaging/build.sh
open dist/OCE.app
```

仓库只提供源码和构建所需资源。应用构建完成后，可在 Finder 中直接打开，也可以运行 `bash packaging/dmg.sh` 生成 `dist/OCE.dmg`。构建脚本不执行 Apple 公证。

首次打包有多个可用身份时，用 `OCE_SIGN_IDENTITY=证书的40位指纹 bash packaging/build.sh` 指定。脚本在 `.tools/oce-signing-identity` 记录证书公开指纹，后续沿用。证书续期后可用同一参数指定新证书。新包必须满足原有正式签名的身份要求。找不到签名身份、签名失败或身份不匹配时停止打包，保留旧包。使用菜单栏或注册 MCP 客户端前，建议将打包后的应用放到固定位置。

## 第一次查询

1. 点击 **新建连接**，选择数据库类型并填写主机、端口和认证信息。暂时不确定库名时可以留空。
2. 点击 **保存并连接**，在侧栏双击目标库。双击表或集合会填入预览查询，确认内容后再执行。
3. 在工作台按 **⌘ Enter** 执行。普通查询默认每页 200 条，按 **⌘ S** 可以收藏当前查询。

| 操作 | 工作台 | 快捷窗口 |
| --- | --- | --- |
| 执行查询 | ⌘ Enter | Enter |
| 搜索收藏 | ⌘ P，跨连接搜索 | ⌘ P，仅显示当前库 |
| 选择数据库 | 双击侧栏库名 | 点击编辑区左下角库名 |

> **使用 MCP 前请确认共享范围。** 在设置中注册并启用 Codex、Claude Code 或 AGY CLI 后，OCE 会自动共享已连接且已选库的连接。默认只读，写入权限可在「MCP 权限」中单独开启。工作台和快捷窗口直接使用数据库账号的权限。

## 工作台操作

1. 点击首页数据库图标，或在侧栏新建连接并选择类型，填写主机、端口和认证信息。连接远端时启用 TLS 并使用对应端口。支持 IPv4 和主机名。
2. 数据库选填。留空后连接，左侧会列出账号可见的数据库。双击库名打开该库的表或集合。填写库名则直接进入该库。连接、切库和刷新不会自动创建查询标签。双击表或集合仅打开标签并填入查询，点击「执行」或按 ⌘ Enter 后才读取记录，右键 SQL 表查看字段。点击「新建查询」或「＋」手动创建查询。
3. 自动生成的预览和字段查询已按子句分行。点击「格式化」可整理当前标签的整段 SQL，操作不会执行查询。格式化采用 PostgreSQL 或通用 SQL 规则，使用方言扩展时请先核对。确认主机和库名后，用 ⌘ Enter 执行选区或光标所在语句。MongoDB 从侧栏打开的集合名只读。新建空白查询时可填写集合名，以 Extended JSON 对象表示筛选条件，以数组表示聚合管道。
4. 结果列自动铺满可用宽度，宽表可横向滚动。拖动表头分隔线只调整左侧列的宽度，双击分隔线恢复全部列的自动宽度。MongoDB 结果按文档展示，每次显示 24 个字段或数组元素。单击左侧箭头折叠文档，单击对象或数组独立展开。单击复制字段值，「复制 JSON」复制完整单条文档。「复制本页」只包含当前页，包括尚未提交的修改。

## 收藏查询

在工作台将鼠标移到标签上，点击星标或按 ⌘S，输入名称后回车保存。再次按 ⌘S 更新收藏，按 ⇧⌘S 另存为副本。星标旁的小圆点表示查询文本或集合有修改，关闭标签前请手动保存。

- 首次收藏后，侧栏在连接列表与数据库对象之间显示当前连接的收藏。双击打开，右键可打开查询、重命名或删除收藏。删除收藏会保留已经打开的标签。
- 按 ⌘P 跨连接搜索收藏名称、连接、数据库或集合。按上下键选择，回车打开。未连接时先验证连接，必要时提示输入密码。若收藏已经打开，会切回原标签并保留当前编辑。确认目标库后按 ⌘Enter 执行。
- 收藏按连接 ID 关联。删除连接后，原收藏无法打开，仍可在 ⌘P 列表右键删除。新建同名连接不会接管旧收藏。
- 收藏保存在 `~/Library/Application Support/OCE/favorites.json`，使用当前用户读写权限。连接密码、结果和待提交的行修改不随收藏保存。查询文本按原文保存，避免在语句中写入密钥。

## 查询工具

- **历史和恢复**。点击查询编辑器上方的「历史」或按 ⌘ Y。工作台和快捷查询共用最近 100 条记录，可搜索语句、连接、库或集合。点击记录只恢复文本，必要时会先连接和选库，不会执行。⇧⌘ T 重新打开最近关闭的工作台查询。翻页、刷新和 MCP 调用不单独记录。空白和超过 64 KiB 的查询跳过。只保留查询及定位信息，不保存结果、行草稿和模板实参。
- **保存历史**。默认仅本次运行保留。勾选「重启后保留」会将已有及后续历史原文写入 OCE 配置目录的 `history.json`，权限为仅当前用户读写。普通语句中的敏感文本也会保存。取消勾选会移除文件，「清空历史」同时清空内存和已开启的持久记录。退出时未执行、未关闭的编辑内容请先收藏。
- **SQL 补全**。输入前缀后，使用 ↑ ↓ 选择、Tab 插入、Esc 取消，或单击候选。根据光标前的内容推荐关键字、当前库已加载的 Schema、表名和当前标签结果列。不会为补全发起查询。暂不解析复杂别名和作用域。
- **时间戳预览**。悬停 SQL 单元格或 MongoDB 标量可预览 10、13、16、19 位时间戳，分别按秒、毫秒、微秒、纳秒显示 UTC 与本地时间，复制仍使用原值。
- **导出**。在工作台结果栏点击「导出」，选择 CSV 或 JSON，填写新文件路径。先提交或放弃行草稿。CSV 包含列头，空值使用未加引号的空字段。用表格软件打开外部数据时注意公式执行风险。SQL JSON 使用 `columns` 和 `rows` 保留重复列名和空值，MongoDB JSON 为文档数组。
- 默认只导出当前页。自动分页查询可选择「全部结果」，从第一页按上次执行的语句逐页读取，请使用稳定唯一排序。各页不共享事务快照。显式限制行数的语句和模板只能导出实际返回的结果。停止、关标签、断开或退出可能留下不完整文件。已有文件不会被覆盖。

## 参数化收藏与多库查询

在工作台选好库，点击侧栏的「收藏查询 → 模板 → 新建参数模板」。从表标签创建时带入表名。在编辑器中修改模板，按 ⌘ S 收藏。示例查询同一设备指定时间之后的记录。

```text
@query
{
  "table": "events",
  "filter": {"device_id": "{{id}}", "ts": {"$gte": "{{since}}"}},
  "sort": "ts",
  "descending": true,
  "limit": 20
}
```

模板使用下文 `oce_query` 的只读结构，连接和库来自标签。PostgreSQL 可加 `schema`，MongoDB 的集合名需与 `table` 一致。在 `filter` 中使用完整字符串占位符，参数名可包含字母、数字和下划线。普通 SQL 和 MongoDB 收藏沿用原有行为。工作台或快捷窗口执行模板时填写参数，输入 `001` 保留文本，`=1735689600000` 和 `=true` 分别表示数字和布尔值。SQL 条件文本不支持单引号、反斜杠或控制字符。

**跨库使用**。在各连接分别收藏模板，填写相同的联合查询组名。先连接各数据源，在侧栏的「收藏查询 → 模板」选择组，核对目标并填写参数。同名参数只填一次。每组最多 8 项，启动前统一校验连接和参数，结果在独立标签展示，各自可能失败，不保证跨库快照。激活标签时仍遵循当前库与 MCP 共享同步规则。

**给 AI 使用**。在收藏弹窗明确勾选允许 MCP 后保存，修改模板内容后需重新勾选。也可重新打开收藏按 ⌘ S 取消授权。只有当前已共享库且允许 MCP 查询时可用。先用 `oce_favorites` 列出模板，再用 `oce_run_favorite` 传入例如 `{"connection":"Development/app","id":1,"params":{"id":"001","since":1735689600000}}`。模板编号以实际列表为准。只开放单个已授权模板，AI 无法通过这两个工具读取原文、历史或执行整组。取消模板授权不影响原有 `oce_query` 权限。

## 结果编辑

双击普通单元格或 MongoDB 字段值，输入后按 Enter 或点到别处暂存，Esc 取消当前输入。高亮行和标签圆点表示本地草稿，编辑不会直接写库。SQL 单元格右键可设为 NULL 或撤销本行修改。MongoDB 文档右侧显示字段类型，悬停顶层字段可以添加或删除字段，新增值使用 JSON，字符串需带双引号。可逐条撤销文档草稿。

「刷新」使用上次执行的查询、集合和当前页码，编辑区中还没执行的新语句不会影响刷新。刷新、翻页或重新执行查询会在有草稿时先询问。点击「确认」核对连接、库、表和修改数量，再点「确认写入」才会提交。成功后重新查询当前页，查询没有稳定排序时行的位置可能变化。提交失败时保留未确认成功的草稿，超时或断网后先刷新核实。桌面编辑沿用当前连接的数据库权限，与 MCP 授权独立。

| 数据库 | 可编辑范围与限制 |
|---|---|
| PostgreSQL | 来源明确且包含完整主键的单表查询。主键、生成列、身份列只读。提交时锁行、核对原值，同批失败回滚。 |
| MongoDB | 普通筛选结果支持修改标量、嵌套值和数组元素。保留 BSON 类型，保护 _id，聚合结果只读。更新时核对原文档。 |
| ClickHouse | 当前库 MergeTree 或 ReplicatedMergeTree 的简单 SELECT * 查询，支持常见标量，排序键、分区键、主键只读。提交前检查主键匹配和原值，写入后回查。主键不保证唯一，避免在相同键并发写入时使用。 |
| TDengine | 当前测试版本 3.4.2.2 不接受普通 UPDATE。行内编辑只读，双击显示提示，不使用同时间戳插入替代。 |

MongoDB 和 ClickHouse 逐条提交，已成功的记录不会随其余记录失败而回滚。没有可用行标识的结果只读。

右击标签标题会选中该标签并打开菜单，可选择「关闭当前窗口」「关闭其他窗口」或「关闭全部窗口」。关闭后可从查询历史恢复符合记录条件的文本，数据库连接保持不变。按 Esc 取消。

## 多节点连接

新建或编辑连接时，点击「＋ 添加节点」增加主机和端口，点击「−」移除该行。仅剩一行时恢复单节点。也可以在「主机」中粘贴逗号或换行分隔的列表，一次替换所有节点，例如 `db-a:5432,db-b:5433`。只粘贴一个 `主机:端口` 时仅更新当前行。各节点共用账号、密码、数据库、TLS 和协议，请只添加同一可信集群的入口。

| 数据库 | 多节点行为 |
| --- | --- |
| PostgreSQL | 工作台和快捷查询按顺序寻找可写节点。MCP 查询使用只读会话，写入独立连接可写节点。 |
| ClickHouse | 每次请求轮换起始节点，建连失败时顺延。请使用数据和表结构一致的副本或分布式表。 |
| MongoDB | 由驱动发现副本集或路由节点。可填写副本集名称、选择读取偏好，默认仅读主节点。读取副本可能有延迟。 |
| TDengine | 按顺序尝试 taosAdapter 地址。REST 在建连失败时切换，WebSocket 在多节点建连时先执行 `SELECT 1` 探测。 |

MongoDB 还可粘贴 `mongodb://db-a:27017,db-b:27017/app?replicaSet=rs0&readPreference=primaryPreferred`。支持 `replicaSet`、`readPreference`、`authSource`、`tls` 和 `ssl`。请在身份验证区单独填写用户名和密码。暂不支持 SRV 地址。

「测试连接」验证当前策略能否访问数据库，不逐台巡检。连接成功后，工作台、快捷查询和 MCP 共用节点配置。OCE 不会在收到 SQL 错误或发送后断线时自动重放语句。若写入结果未知，请先核实再重试。

## 快捷查询和后台运行

点击主窗口红色关闭按钮，或右击菜单栏 OCE 图标选择「退出 OCE…」，都会显示同一个确认框。「后台运行」隐藏主窗口并保留连接和查询。「退出 OCE」关闭全部窗口并释放快捷键，已保存的连接配置会保留。按 Esc 取消。后台运行只作用于本次启动，不添加登录项或后台服务。

1. 点击菜单栏 OCE 图标或按全局快捷键（默认 ⌃⌥⌘J） 打开快捷窗口。快捷键注册失败时可用菜单栏图标。右击图标选择「打开主窗口」可回到完整工作区。
2. 单击卡片，或用上下方向键选择后回车。每个在线连接显示一张独立的毛玻璃卡片，默认使用工作台当前库。工作台未选库时，进入快捷编辑区自动展开数据库列表。点击左下角常驻的库名可搜索并切换数据库。成功加载表或集合后，快捷窗与工作台同步当前库，已开启的 MCP 共享随当前库切换。保留查询文本，清空旧结果和 MongoDB 集合名，不自动执行。切换失败时保留原库。查询进行中或有未提交的结果修改时，请先完成处理。
3. 当前连接和数据库有收藏时，编辑区右上角会显示星标和数量，输入后只显示星标。单击星标或按 ⌘P，可用上下键选择、回车填入，超过 6 条时可按名称或集合搜索。Esc 先收起列表。选择只加载查询和 MongoDB 集合，不自动执行，也不改写原收藏。替换手写草稿前会提示确认。
4. 输入 SQL 后按 Enter 执行选区或光标所在语句，Shift + Enter 换行。MongoDB 需填写集合名和 JSON 筛选条件或聚合管道。快捷查询不创建主窗口标签。
5. 执行后，结果抽屉从编辑区下方展开，展开或收起时保持编辑区左上角的位置，两者之间留出 10 点透明间距。编辑区固定为 280 点高，结果抽屉最高 350 点。新查询会替换同一抽屉中的结果。单击或拖动顶部横条收放抽屉，点击「×」关闭结果并保留 SQL。关闭执行中的结果时，客户端停止等待，服务端可能仍在执行。
6. 点击 SQL 编辑区右下角的展开图标，将当前查询及结果移到完整工作台的新标签，不会重复执行。
7. 选择连接卡片时，点击窗口外或按 Esc 可隐藏快捷窗口。在切库菜单中按 Esc 只收起菜单。进入编辑区后，点击窗口外会保留工作区和查询结果。回到快捷工作区后按 Esc 关闭。再次打开会显示连接卡片，选择同一数据库可继续上次查询。切换到另一张卡片会清空上次的临时查询。

点击侧栏底部的齿轮「设置」，点击或拖动外观滑块，左侧太阳为浅色，右侧月亮为深色。这里也可以修改快捷查询组合键，以及开关「在菜单栏显示 OCE」。开启后，在支持此设置的 macOS 上还可通过「系统设置 → 菜单栏 → 允许在菜单栏显示」管理可见性。隐藏图标后仍可使用已注册的快捷键。系统设置由 macOS 管理。

## 快捷键设置

在「设置 → 快捷键」点击操作右侧的键帽，然后按下新组合。录制时按 Esc 取消。修改成功后立即生效并保存到本机 `shortcut.json`，原有全局快捷键设置继续有效。点击行尾回转箭头恢复单项，也可以选择「全部恢复默认」。本文中的快捷键均为默认值。

| 操作 | 默认快捷键 |
| --- | --- |
| 全局唤起快捷查询 | ⌃⌥⌘J |
| 快捷窗口执行查询 | Enter |
| 工作台执行查询 | ⌘ Enter |
| 保存收藏 / 另存为收藏 | ⌘S / ⇧⌘S |
| 搜索收藏 | ⌘P |
| 查询历史 / 恢复最近关闭的查询 | ⌘Y / ⇧⌘T |
| 接受 SQL 补全 / 取消操作 | Tab / Esc |

- 应用内组合使用 ⌘ 或 ⌃ 搭配字母、数字或回车，可再加其他修饰键。常用的复制、粘贴等编辑键保留。两个执行操作可使用同一组合。快捷窗口的 Shift + Enter 换行、列表回车确认和录制时的 Esc 保持不变。
- 全局快捷键也可直接在「设置 → 快捷查询」修改。按住 ⌃、⌥、⇧、⌘ 中至少两个键，再按字母或数字。OCE 检查已启用的系统快捷键并尝试独占注册。
- 按美式键盘的物理位置记录。发现冲突、全局注册失败或保存失败时保留原绑定。其他应用内部的快捷键和被系统提前拦截的按键可能无法检测。

## 外观

侧栏底部显示 OCE 自身的资源占用，每 2 秒更新一次，窗口最小化时暂停。CPU 按单核满载 100% 计算，多核并行时可超过 100%，首次采样前显示「—」。MEM 显示 macOS 统计的进程物理内存占用。将鼠标悬停在读数上可查看说明。

当前标签顶部有蓝色标记，侧栏同步高亮对应的表。拖动编辑器底部的短横条可调整查询区和结果区的高度。点击侧栏底部左侧的月亮或太阳按钮，macOS 原生标题栏和工作区会同步切换深浅模式。首次启动跟随系统，手动选择后会记住偏好。

## 连接状态

- 编辑连接时不读取钥匙串。密码框显示「留空沿用」时，留空会继续使用原密码，输入新密码可替换它。只修改连接名称并选择「仅保存」会原样保留密码密文。修改主机、账号等与密码绑定的信息后保存，需要解密并重新加密原密码。测试连接或保存并连接时，若沿用原密码，也会按需解密。
- 在新建或编辑窗口选择「仅保存」会校验连接名称和节点格式并保存到本机，不访问数据库。已连接的会话继续使用原配置，断开再连接后使用新配置。「保存并连接」会先验证连接，成功后才保存并切换。
- 同一数据库类型有多个连接时，侧栏默认折叠该组。单击组头展开或收起。组头显示连接总数，有已连接的会话时显示已连接数 / 总数。折叠不会断开连接。单个连接直接显示。
- 在主工作台双击未连接的条目，或单击右侧的「连接」。单击已连接的条目即可切换。拖动侧栏右边缘可调宽度，连接、切库和断开会保留当前宽度。
- 已保存的密码会自动用于连接。若钥匙串拒绝访问或密码解密失败，连接行会提示错误，可重试或编辑连接，不会紧接着要求输入数据库密码。没有保存密码或数据库拒绝凭据时，按提示输入数据库密码并按回车。网络错误后重试同一请求会复用已输入的密码，未勾选记住密码时不会写入磁盘。
- 绿色「已连接」表示本次已成功获取数据库目录，浅色描边和底色表示选中的连接，当前库名在连接状态下方。工作台按查询建连，状态不代表持续在线。点击刷新可重新验证。切换已连接的配置会恢复它上次选择的数据库。
- 点击库名展开列表，「当前」标识正在使用的库，「已打开」标识已有查询标签的其他库。双击另一库即可切换。切库不会修改配置里的默认库名。
- 点击连接右侧的「断开」。若有标签页，会列出受影响的查询供确认。断开保留配置，其他连接不受影响。

PostgreSQL 留空时先连接 postgres。若库不存在或没有连接权限，再尝试用户名同名库和 template1。三者都不可用时，请填写有权访问的库。库列表只显示允许连接且当前角色有 CONNECT 权限的库，表目录按 information_schema.tables 可见范围展示，按 Schema 分组，默认展开 public，单击分组名可折叠或展开。「显示系统对象」控制 information_schema 和 pg_ 开头的模式。搜索表名或 schema.table 可跨可见分组查找，清空搜索恢复原来的展开状态。MongoDB 的认证库独立设置。

## MCP 查询与写入

1. 将 OCE.app 放到「应用程序」或其他固定位置，打开「设置 → MCP 客户端 → 管理」。勾选需要注册的客户端，点击「应用更改」，重启对应客户端。安装新客户端后可点「重新检测」。OCE 会在获取数据库目录时检查当前应用的有效注册，不会执行发现的客户端。
2. 至少一个客户端注册并启用后，OCE 自动共享每个已连接且已选库的连接，默认只读，后续连接也会自动加入。侧栏绿色 MCP 标记只显示状态。仅浏览库列表时不共享。刷新目录或切库成功后，旧临时 ID 失效，当前库自动获得新的 ID。新建 Agent 会话，试着说「用 OCE 列出共享数据库，查找名称包含 meter 的表」。后台运行时仍可查询，断开连接、退出 OCE 或在设置中移除最后一项注册会停止相应共享。若在 OCE 外编辑了注册，请在管理面板点击「重新检测」同步状态。
3. 确认目标连接和库名后，可以说「用 OCE 查 telemetry 库 devices 集合中 site 为 A 的最新 5 条，只返回 ts 和 power」。对于有专用审计或访问要求的环境，继续使用规定的访问渠道。

### MCP 权限

打开「设置 → MCP 权限」。首次安装或从旧版本升级时，连接列表、表目录、字段详情、查询和批量查询默认全部勾选。新增、更新、删除默认关闭，可独立开启。关闭查询会同时关闭批量查询。选择「恢复默认」后保存可回到只读状态。

设置作用于全部客户端和所有当前及后续共享的库，不影响手动查询。权限保存在 OCE 数据目录的 `mcp-permissions.json`，随应用内卸载清理。保存后，服务端会检查后续请求和排队中的操作，已发送给数据库的语句可能继续执行。若客户端缓存了工具列表，刷新工具列表或重启客户端即可查看新增工具。

写操作受数据库账号权限、表引擎及版本限制。仅支持目录内的单表或集合，拒绝原始 SQL、空筛选和无条件更新或删除。多个条件按 AND 匹配。SQL 会修改全部匹配行，请优先按唯一键定位。MongoDB 更新或删除一条匹配文档。TDengine 同时间戳插入可能覆盖原值，UPDATE 需要服务端支持，实测 3.4.2.2.community 拒绝该语句。OCE 不会自动改成插入。ClickHouse 更新与删除使用异步 mutation，提交成功不保证数据立即可见。请求超时或连接断开后请先核实结果，避免重复写入。

### 客户端检测与注册

检测范围包括系统和用户的「应用程序」目录、PATH、Homebrew、常见本地命令目录与 Node 版本管理器。未找到应用或命令的客户端不能新增注册。悬停可核对实际路径。检测不代表客户端已加载配置，自定义安装目录、非默认配置或组织策略可能影响使用。

| 客户端 | macOS 默认用户配置 |
|---|---|
| Codex | `~/.codex/config.toml` |
| Claude Code | `~/.claude.json` |
| AGY CLI | `~/.gemini/config/mcp_config.json` |

AGY CLI 仅检测可执行的 `agy` 命令。它与 Antigravity 桌面版共用全局 MCP 配置，注册和移除可能同时影响两端。旧版其他客户端的注册不参与自动共享判断。升级时保留这些配置，确认卸载 OCE 时仍会清理属于当前副本的旧注册。客户端列表仅管理注册，不限制哪些本地进程可以调用已开启的服务。

每个选中的客户端使用同一份 `OCE.app/Contents/MacOS/oce --mcp`。勾选「其他副本」会将原启动路径更新到当前应用。同名冲突、无法解析或符号链接配置会保留原样。已注册和已检测是两个独立状态，单个客户端失败时其他项仍可完成。

### 客户端权限与旧版规则

注册、更新和移除 MCP 只修改 OCE 的注册信息，保留客户端原有的沙箱、审批设置和目录规则。OCE 不再添加目录保护规则。通信入口 `OCE-mcp.sock` 仍限制为当前用户。MCP 子进程从 OCE 获取工具权限，无需打开凭据目录。无共享连接时工具列表按默认只读展示，实际操作仍须通过 OCE 校验。

升级不会自动撤回旧规则。「设置 → MCP 客户端 → 管理」仅在发现旧版文件密钥、可撤回的旧规则或需要检查的记录时显示相应提示，处理完自动隐藏。即使已经取消注册，也可单独撤回。应用内确认卸载时仍会清理旧版 OCE 添加且仍匹配的规则。

### 工具

| 工具 | 用途 |
|---|---|
| `oce_favorites` | 传入 connection，列出此库允许 MCP 使用的模板编号、名称及参数名 |
| `oce_run_favorite` | 传入 connection、id、params，使用与 oce_query 相同的权限、目录检查与结果限制 |
| `oce_insert` | 新增单条记录，传入 connection、table、values |
| `oce_update` | 更新匹配记录，传入 connection、table、非空等值 filter 和 values |
| `oce_delete` | 删除匹配记录，传入 connection、table、非空等值 filter |
| `oce_connections` | 列出当前共享的连接名、库名、别名、类型和临时 ID，重新授权后 ID 更新 |
| `oce_tables` | 搜索已加载的目录，支持 `search` 和 `offset`，每批最多 100 个，包括目录内的系统对象 |
| `oce_describe` | 查询字段名、类型和可用的注释。MongoDB 根据前 8 条文档推断顶层字段，可能遗漏稀有字段。传 `refresh: true` 可强制刷新 |
| `oce_batch` | 在同一库中依次执行 1 到 8 条独立查询，按顺序返回结果或单项错误。整批共用 12 秒超时和 512 KiB 结果上限 |
| `oce_query` | 查询单表或集合，支持筛选、字段、排序、计数和分页。默认 30 条，最多 200 条，结果上限 512 KiB，单次处理超时 12 秒 |

所有需要 `connection` 的工具均可直接使用 `连接名/库名` 或唯一的库名，无需先列出连接。名称需精确匹配。重名时使用临时 ID。形似 ID 的 24 位十六进制库名需使用完整别名。别名会按当前共享列表解析，若需锁定特定会话请使用临时 ID。

字段缓存按授权、Schema 和表隔离，有效期 5 分钟。每个授权最多保留 32 份结构，超过 64 KiB 的单份结构不缓存。撤销授权同时释放缓存。业务查询结果不缓存。

以下 `oce_batch` 示例在一次 MCP 调用中取最近 5 条记录并统计数量。各项仍会分别访问数据库，不保证同一事务快照。

```json
{
  "connection": "Development/default",
  "queries": [
    {"table": "devices", "sort": "ts", "descending": true, "limit": 5},
    {"table": "devices", "count": true}
  ]
}
```

`oce_query` 的时间范围示例，时间值的类型与精度应匹配目标字段。

```json
{
  "connection": "<oce_connections 返回的 ID>",
  "table": "devices",
  "fields": ["ts", "power"],
  "filter": {"ts": {"$gte": 1735689600000, "$lt": 1735776000000}},
  "sort": "ts",
  "descending": true,
  "limit": 5
}
```

oce_query 在 SQL 库中采用结构化参数生成单条 SELECT，支持等值、范围和空值筛选，PostgreSQL 默认使用 public。MongoDB 使用聚合管道，允许 match、group、project、sort 等只读阶段，拒绝脚本、写入和跨集合阶段。SQL 结果为列名与字符串或空值组成的行，MongoDB 返回 Relaxed Extended JSON。结果中的 `more` 表示还有记录，`client_reused` 表示复用了驱动客户端，驱动在网络中断后可能自行重连。

安装后默认自动共享。授权范围包含这份目录中的所有表和集合，建议使用最小权限的只读账号。相同 macOS 用户下的本地进程可通过 Unix 套接字发起已授权的读写操作。OCE 不开放网络监听端口，凭据留在桌面进程内，查询结果会发给调用方。每个授权首次查数据时创建独立客户端，后续查询复用该客户端。撤销授权会停止本地等待，服务端已收到的请求可能继续执行。

## 使用边界

- 工作台和快捷窗口的查询按账号权限执行，可能写入数据。优先使用只读账号。没有生产操作拦截。SQL 分句只处理常用引号和注释，复杂语句请明确选中单条执行。
- 工作台和快捷窗口每次执行独立建连。跨请求事务、临时表、USE 上下文均不保留。关闭标签或断开连接后，超出历史记录范围的未保存查询会丢失。停止和超时仅保证客户端停止等待，无法确认服务端已取消。
- 主工作台和快捷窗口的普通 SELECT、MongoDB 筛选及只读聚合默认每页 200 条。每次多取一条判断是否有下一页。翻页按上次执行的语句和集合重新请求，编辑后点执行从第一页开始。需要稳定顺序时使用唯一排序键（SQL ORDER BY 或 MongoDB 聚合 $sort）。数据变化可能导致偏移翻页重复或漏行。显式 LIMIT、OFFSET、FETCH、$skip、$limit 保留原样。写入语句、多语句和部分特殊查询不自动分页。每次预览仍有 1000 行和约 16 MiB 的保护上限。数据库和表目录不受 1000 行预览上限影响。TDengine REST 完整响应仍限 16 MiB，超限时可改用 WebSocket。驱动、渲染、多个标签页的实际总内存会更高。
- 连接配置位于 `~/Library/Application Support/OCE/profiles.json`。新连接默认勾选「在本机记住密码」。勾选并保存后，密码以 AES-256-GCM 密文写入配置，首次生成的随机主密钥保存在 macOS 默认钥匙串中，`password.key` 保存查找索引，请勿删除。两个文件均以仅当前用户可读写的权限创建。取消勾选后保存或删除连接，会移除该连接的密文。
- 首次成功读取钥匙串主密钥后，OCE 在内存中保留这把密钥。同一次运行中，编辑、连接和保存不同连接可复用它。选择「后台运行」会保留缓存，锁屏或随后锁定钥匙串也不会清除它。要结束本次授权，请选择「退出 OCE」。重新启动后是否提示由 macOS 决定。切换主密钥会重新读取，撤回目录保护也会独立校验钥匙串。
- 升级不会自动迁移旧的 32 字节文件密钥。迁移前，能读取配置和密钥文件的程序仍可解密密码。先退出其他 OCE 副本，在「设置 → MCP 客户端 → 管理」选择「迁移到钥匙串…」。程序校验所有已保存密码，写入并回读主密钥后才原子替换密钥文件，不改写连接配置。迁移沿用原密钥，旧备份仍可能解密密码。迁移成功后旧版无法读取这些密码，当前不提供逆向迁移。从临时签名换到 Apple 签名时，旧钥匙串条目可能仍需重新授权。确认是可信的 OCE 副本后，可按需选择「始终允许」。直接运行开发版不沿用正式包的身份。钥匙串不可用时不会改用文件密钥。
- 重新启动 OCE 并确认记住的密码能连接后，如需恢复 Codex 权限，在同一面板对 Codex 单独确认「撤回目录保护…」，重启客户端并新建会话验证 Docker。仅撤回 OCE 有记录且仍匹配的设置，保留 MCP 注册和数据库授权。撤回后客户端可能读取连接信息、收藏、查询历史等文件。需要这些文件继续受保护时请保留规则。
- 早期版本按连接存储的钥匙串密码需重新输入一次。新版不会读取或删除这些旧记录。
- ClickHouse 使用 HTTP 的 JSONCompactEachRowWithNamesAndTypes 格式，请不要指定其他 FORMAT。TDengine 需要 taosAdapter。Tokio 保持 1.53 系列，1.54 与 taos-ws 0.12.3 的零容量缓冲区冲突。
- 暂无 SSH 隧道和跨请求事务。未验证远端 TLS、长时间运行和生产数据。

## 卸载

在「设置 → MCP 客户端 → 管理」取消勾选并应用更改，可单独移除某个客户端的注册。重启该客户端以结束已有进程。仍有启用的注册时，现有共享保持不变。注册控制自动启动，不隔离数据库权限。需要立即停止共享某个库时，请断开该连接。通过应用内的「卸载 OCE」会检查并移除各客户端指向当前副本的注册。如果部分配置无法修改，可以选择跳过未处理的配置继续卸载。

先将需要保留的收藏复制到应用目录以外，退出其他 OCE 实例。在正在使用的 OCE.app 中点击侧栏底部的「设置 → 卸载 OCE…」并确认。此操作会清除当前用户的 profiles.json、收藏查询 favorites.json、查询历史 history.json、password.key 及其引用的钥匙串主密钥、外观、快捷键和菜单栏偏好，以及 OCE 保存配置时生成的临时文件，移除已空的配置目录，将当前应用包移入废纸篓并释放菜单栏图标和全局快捷键。各副本共享的连接配置和密码无法从废纸篓恢复。直接拖走应用不会触发清理。旧版钥匙串记录、macOS 管理的授权记录与缓存、系统日志、备份、下载的安装包和其他副本不在清理范围内。

## 构建与验收

在项目根目录运行 `cargo test --locked`。界面验收另需 Node.js、Playwright 和 Google Chrome。使用 `cargo build --locked --features mirror` 构建测试版本，测试数据和截图写入 `.tools/`。

<details>
<summary>展开 MCP、界面和数据库集成测试步骤</summary>

安装与卸载验收在构建 mirror 后执行 `MCP_INSTALL_CHECK=1 node tests/ui.cjs 210,112 55,758 213,528 398,383 398,424 398,465 799,514 799,514 55,758 213,528 398,424 799,514 398,383 398,465 799,514 799,514`。将 `MCP_INSTALL_CHECK=1` 改为 `MCP_INSTALL_CHECK=workspace` 可在新的空测试目录验证注册前后工作区模式保持不变。测试使用独立的 `.tools/sandbox/agents`，通过 Codex CLI 验证注册信息，并检查其他客户端的配置文件。

权限验收使用 `OCE_TEST_DARK=1 MCP_CHECK=permissions node tests/ui.cjs 210,112 55,758 212,492 406,460 406,374 785,554 restart 210,112 55,758 212,492 800,235 785,554`，覆盖授权、重启和恢复默认。

MCP 验收使用 `cargo test --locked --offline` 的本地 MongoDB 模拟服务，并在构建 mirror 后运行 `MCP_CHECK=1 TD_CHECK=1 node tests/ui.cjs 210,112 210,112`。两者都需要本机回环端口权限。

运行 `bash tests/signing.sh` 检查身份选择、临时签名拒绝和更新校验。运行 `bash packaging/build.sh` 构建本机应用，再运行 `bash packaging/dmg.sh` 生成并验证带有 Finder 文件图标和挂载卷图标的 `dist/OCE.dmg`。如使用本项目内工具链，可在当前终端执行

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

多节点界面回归可执行 `NODE_CHECK=paste node tests/ui.cjs 210,31 530,232 446,385 paste-nodes 807,667`。执行 `NODE_CHECK=existing MCP_CHECK=1 TD_CHECK=1 node tests/ui.cjs 210,112 210,112` 验证首节点离线时的 MCP 查询。

真实集成测试使用 Docker，设置 TD_PASS 为临时容器的默认测试密码后执行 `bash tests/live.sh`。脚本只应在本机隔离测试环境运行。已验证 PostgreSQL 16、ClickHouse 24、MongoDB 7 空集合查询及聚合、TDengine 3.0.5.0 和 3.4.2.2.community 的 REST 和 WebSocket 版本查询。PG 和 CH 百万行生成查询验证达到预览上限后截断，未测完整导出和大查询内存峰值。


</details>

## 图标

应用图标的矢量源文件是 [oce.svg](assets/oce.svg)。修改后在装有 librsvg 的 Mac 上运行 `bash packaging/icons.sh`，再执行打包脚本。构建使用项目自带的 PNG 和 ICNS，应用运行时不下载图片。

数据库图标只用于标识对应的连接类型，来自 [PostgreSQL](https://www.postgresql.org/media/img/about/press/elephant.png)、[ClickHouse](https://clickhouse.com/favicon.ico)、[MongoDB](https://www.mongodb.com/favicon.ico) 和 [TDengine 官网](https://tdengine.com/) 的[站点图标](https://eujqw4hwudm.exactdn.com/wp-content/uploads/favicon.ico)。
