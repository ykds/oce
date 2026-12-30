<p align="center">
  <img src="assets/oce.png" width="72" alt="OCE 应用图标">
</p>

<h1 align="center">OCE</h1>

<p align="center"><strong>用 Rust 构建的轻量桌面数据库客户端</strong><br>
从任意应用唤起快捷窗口。把查询和结果一起移到工作台继续分析，无需重新执行。</p>

<p align="center">
  <img src="assets/pg.png" width="16" alt="">&nbsp;PostgreSQL　
  <img src="assets/ch.png" width="16" alt="">&nbsp;ClickHouse　
  <img src="assets/mongo.png" width="16" alt="">&nbsp;MongoDB　
  <img src="assets/td.png" width="16" alt="">&nbsp;TDengine
</p>

| OCE 亮点 | 使用体验 |
| --- | --- |
| **[轻量运行](#资源占用)** | Apple 芯片版 DMG **19.4 MB**，安装后 **36.5 MB**。空闲平均内存 **133 MB**，CPU **1.0%**。 |
| **[快捷查询](#快捷窗口)** | 按 `⌃⌥⌘J`（macOS）或 `Ctrl+Alt+J`（Windows）唤起快捷窗口，不占用工作台标签。 |
| **[多库联查](#参数模板与多库查询)** | 只填一次设备编号，就能跨库查询设备档案、运行状态和最近告警，分标签对照结果。 |
| **[AI 查库](#连接-ai-客户端)** | 通过 MCP 让 Codex、Claude Code 查询共享库，无需向 AI 提供密码。默认只读，增删改可分别授权。 |

<p align="center">
  <a href="#第一次查询">快速上手</a> · <a href="#在工作台写查询">工作台</a> · <a href="#常用快捷键">快捷键</a> · <a href="#构建与验收">从源码构建</a> · <a href="docs/guide.md">使用指南</a>
</p>

[![PostgreSQL 工作台，设备查询及分页结果](docs/images/workspace.png)](docs/images/workspace.png)

## 第一次查询

1. 点 **新建连接**，选择数据库类型，填写主机、端口和账号。库名可以先留空。
2. 点 **保存并连接**，在右侧「对象浏览器」双击库名，再双击表或集合。OCE 会填入预览查询，等你确认后再执行。
3. 点 **执行**，或按 macOS 的 `⌘ Enter`、Windows 的 `Ctrl+Enter`。普通查询默认每页 200 条。

工作台和快捷窗口都按数据库账号的权限执行语句，建议先用只读账号。本文截图来自 macOS 测试版，使用模拟数据，点击可查看大图。

## 快捷窗口

先在工作台连好数据库，再从任意应用中按 `⌃⌥⌘J`（macOS）或 `Ctrl+Alt+J`（Windows）打开快捷窗口。也可以点击菜单栏或系统托盘中的 OCE 图标。整个查询过程都可以在小窗里完成，工作台不会多出临时标签。

### 用卡片选择连接

唤起快捷窗口后，每个在线连接对应一张卡片。左侧图标表示数据库类型，右侧两行分别显示连接名和当前库名。蓝色短线标出当前选中的卡片。

<p align="center">
  <a href="docs/images/quick-cards.png"><img src="docs/images/quick-cards.png" width="270" alt="连接选择卡片，当前选中 PostgreSQL 设备监控的 app 库，下方是 ClickHouse 运营分析的 default 库"></a>
</p>

用 `↑` `↓` 切换卡片。图中已选中「设备监控」。按 `Enter` 进入 `app` 库，按 `↓` 再按 `Enter` 则进入「运营分析」的 `default` 库。也可以直接单击卡片。按 `Esc` 或点击卡片窗口外即可收起。

卡片显示「选择数据库」时，进入后会自动展开库列表。如果找不到目标连接，先回到工作台连接它。仅保存的离线连接不会出现在这里。

### 选库和调用收藏

1. **核对数据库**　默认沿用工作台当前库。点左下角的库名可搜索并切库。切库会保留查询文本，清空旧结果和 MongoDB 集合名，并同步工作台和已开启的 MCP 共享。
2. **载入收藏**　点右上角的星标，或按 `⌘P`（macOS）或 `Ctrl+P`（Windows），用方向键选择当前库的收藏，例如图中的「设备运行概览」。按 `Enter` 只填入查询，确认语句后再按一次才执行。没有收藏时，直接输入 SQL，或填写 MongoDB 集合名和 JSON 查询条件。

<p align="center">
  <a href="docs/images/quick-database.png"><img src="docs/images/quick-database.png" width="410" alt="在快捷窗口左下角搜索数据库，当前选中 default"></a>
  <a href="docs/images/quick-favorites.png"><img src="docs/images/quick-favorites.png" width="410" alt="从当前库的五条收藏中选择设备运行概览"></a>
</p>

### 查看结果和继续分析

输入 SQL 时用 `Tab` 接受补全。按 `Enter` 执行选中的 SQL 或光标所在语句，`Shift+Enter` 换行。执行参数模板时，先在弹窗里填写参数。结果在编辑区下方展开，可以翻页、刷新、单击复制值，也可以双击可编辑的单元格暂存修改。

<p align="center">
  <a href="docs/images/quick.png"><img src="docs/images/quick.png" width="470" alt="快捷窗口执行设备运行概览，在下方结果抽屉查看在线状态、站点和功率"></a>
</p>

| 接下来想做什么 | 操作 |
| --- | --- |
| 留出空间改语句 | 单击或拖动结果顶部横条收起抽屉。点「×」清除结果，保留查询文本。 |
| 切回其他应用 | 点编辑区外会保留小窗和结果。菜单打开时，按 `Esc` 先收起菜单。在编辑区按 `Esc` 隐藏小窗，再次唤起并选择同一连接和库可继续。换到另一张连接卡片会清空临时查询。 |
| 导出结果或对照其他查询 | 点编辑区右下角的展开图标，把查询和结果一起移到工作台的新标签，**无需重新执行**。 |
| 隐藏主窗口 | 关闭主窗口时选「后台运行」。连接和已开启的 MCP 共享会保留，右击菜单栏或系统托盘中的 OCE 图标可重新打开主窗口或退出。 |

可在「设置 → 快捷键」修改唤起组合键。[快捷窗口操作细节](docs/guide.md#快捷查询和后台运行)

## 连接与数据库

同一个工作台可以同时打开多个连接。侧栏按数据库类型分组，默认展开，重启后记住折叠状态。组头的 `1/2` 表示两个连接中有一个在线。切换连接时会恢复上次选择的库。只想先配好连接时，选「仅保存」即可离线保存配置。

| 数据库 | 连接与查询 | 多节点策略 |
| --- | --- | --- |
| PostgreSQL | 按 Schema 浏览表，搜索 `schema.table`，查看字段 | 手动查询按顺序寻找可写节点 |
| ClickHouse | 用 HTTP / HTTPS 执行 SQL，浏览宽表 | 轮换起始节点，建连失败时顺延 |
| MongoDB | 用 Extended JSON 筛选或聚合，可单独设置认证库 | 驱动发现副本集或路由节点，可指定读取偏好 |
| TDengine | 通过 taosAdapter 的 WebSocket 或 REST 查询时序数据 | 按顺序尝试多个入口 |

连接同一集群时，可以在主机栏粘贴 `db-a:5432,db-b:5433`。各节点共用账号和连接选项。语句发出后若连接中断，OCE 不会自动重放，请先核实写入结果。[多节点配置](docs/guide.md#多节点连接)

TDengine REST 和 ClickHouse HTTP 直接连接数据库，不使用 HTTP 代理。TDengine 的「测试连接」和「保存并连接」都用服务器版本查询验证连接。选定数据库后可立即执行 SQL，后台加载超级表。点击「加载普通表和子表」才会查询这些表，每批最多 200 项。对象搜索、表名补全和 MCP 表目录仅覆盖已加载的对象。已知表名时可直接输入，字段补全会按需读取表结构。

## 在工作台写查询

- **对象浏览器**　连接成功后从右侧展开，可切库、刷新、搜索表或集合。双击表打开查询，右击 SQL 表可查看字段。打开查询后自动收起，点右上角「对象浏览器」可再次展开。展开时浮在工作区上方，编辑器和结果表保持原宽。
- **表与集合设置**　右击对象，选择「查看表设置」或「查看集合设置」。独立只读标签页支持搜索、复制和刷新。PostgreSQL 的「存储参数」会高亮 `WITH (...)` 显式配置，并列出可查的默认值。DDL 根据系统目录重建，仅供参考。ClickHouse 可查看引擎、键和含 TTL、SETTINGS 的定义，MongoDB 可查看集合选项、验证规则和索引，TDengine 可查看表结构、子表标签值和 TTL。
- **编辑 SQL**　工作台和快捷查询支持关键字、Schema 和表名补全，首次执行前就能补全字段。例如输入 `SELECT * FROM devices d WHERE d.`，就能查看该表的字段候选。输入 `test`、`device` 或 `vpp_device` 都能匹配 `vpp_test_device`。用方向键选择，按 `Tab` 插入。点「格式化」整理整段 SQL，选中一段可单独执行。
- **查看结果**　工作台在库名旁显示可识别的当前表名，悬停可查看全名。拖动分隔线调整编辑区高度和列宽，双击列分隔线恢复自动宽度。悬停时间戳可对照本地时间与 UTC，复制时保留原值。
- **刷新与翻页**　两者都沿用上次执行的查询。修改语句后重新执行，从第一页开始。每次手动查询独立建连，跨请求事务和临时表不会保留。
- **停止查询**　点「停止」后，OCE 停止接收数据，服务端可能仍在执行。遇到写入超时或断线，先核对结果再决定是否重试。

## 复制与导出

单击单元格可复制当前值。工作台的「复制本页」会带上列名，用制表符分隔各列，可直接粘贴到表格中。**复制内容包含尚未提交的修改。**

导出前请先提交或放弃修改。点击「导出」，选好 CSV 或 JSON 后，点击「保存位置」旁的「选择…」指定目录和文件名，也可以直接输入路径。默认保存当前页，不覆盖同名文件。SQL 的 JSON 文件分别保存列名和数据行，能保留重复列名和空值。MongoDB 导出为文档数组。

自动分页的查询还可以导出「全部结果」。OCE 会从第一页重新读取，各页不共享快照，建议按唯一键排序。中途停止可能留下不完整文件。

<p align="center">
  <a href="docs/images/export.png"><img src="docs/images/export.png" width="446" align="middle" alt="导出格式、范围和保存路径"></a>
</p>

## 收藏、历史与恢复

- **长期复用**　点标签上的星标保存查询，可以更新原收藏或另存副本。星标旁的小圆点表示内容已修改。工作台支持跨连接搜索，快捷窗口只显示当前库的收藏。
- **找回临时查询**　工作台和快捷窗口共用最近 100 条历史。按语句、连接、库或集合搜索，点击记录只恢复文本。误关标签时也能直接恢复最近关闭的查询。
- **重启后保留**　历史默认只在本次运行中保存。勾选后，OCE 会把查询原文写入本机，语句中的敏感值也会保留。历史不保存结果、行草稿或模板实参。

<p align="center">
  <a href="docs/images/favorites.png"><img src="docs/images/favorites.png" width="410" align="middle" alt="按名称、连接或数据库搜索收藏"></a>
  <a href="docs/images/history.png"><img src="docs/images/history.png" width="410" align="middle" alt="从历史中恢复已执行或已关闭的查询"></a>
</p>

## 参数模板与多库查询

排查一台设备时，你可能要在 `app` 库查设备档案，再到 `analytics` 库查最近告警。把这两条查询存入同一组，以后只需输入一次设备编号。

1. **创建模板**　先选中 `app` 库，打开「收藏查询 → 模板 → 新建参数模板」。在 `filter` 中用 `{{id}}` 代表设备编号，收藏为「设备档案」。在 `analytics` 库同样创建「最近告警」。
2. **设置查询组**　保存这两个模板时，都在「联合查询组」中填写「设备排查」。组名留空时，模板仍可单独执行。无需开启 MCP 授权。
3. **执行整组**　连接各数据源，再次打开「模板」。在左侧选「设备排查」，核对右侧的连接和库，在 `id` 中输入一次 `D10086`，点「执行整组」。每个结果在独立标签中打开，每组最多 8 个模板。

<p align="center">
  <a href="docs/images/template-save.png"><img src="docs/images/template-save.png" width="350" align="middle" alt="在设备档案的收藏设置中填写联合查询组，MCP 授权保持关闭"></a>
  <a href="docs/images/templates.png"><img src="docs/images/templates.png" width="450" align="middle" alt="选择设备排查组，核对 app 和 analytics 两个库，共用设备编号 D10086"></a>
</p>

切换结果标签时，当前库也会切换。如果已开启 MCP 共享，请留意共享的目标库会随之改变。

<details>
<summary>查看「最近告警」的只读模板示例</summary>

```text
@query
{
  "table": "events",
  "filter": {"device_id": "{{id}}", "severity": "warning"},
  "sort": "ts",
  "descending": true,
  "limit": 20
}
```

输入 `001` 会保留前导零。数字或布尔值加 `=` 前缀，例如 `=42`、`=true`。各库独立执行，结果不保证来自同一时刻。[完整模板说明](docs/guide.md#参数化收藏与多库查询)

</details>

## 浏览和编辑结果

MongoDB 支持用对象写筛选条件，用数组写聚合管道。结果按文档展示，点箭头展开嵌套对象和数组，右侧显示 BSON 类型。点字段值复制单个值，点「复制 JSON」获取完整文档。

[![深色模式下的 MongoDB 文档，展开 tags 数组并显示字段类型](docs/images/mongodb.png)](docs/images/mongodb.png)

双击可编辑的值，按 Enter 暂存修改。高亮行表示本地草稿。右击 SQL 单元格可撤销本行修改，或将可编辑字段设为 `NULL`。点「确认」核对目标库、表和修改数量，再点「确认写入」才会提交。

右击 SQL 结果单元格选择「删除此行」，或点 MongoDB 文档右上角的「删除文档」。可以逐条撤销，点「确认」核对目标和数量，再点「确认并删除」才会写入数据库。无法定位单条记录时不显示删除入口。

| 数据库 | 可编辑范围 |
| --- | --- |
| PostgreSQL | 包含完整主键的单表查询。主键、生成列和身份列只读，同批失败会回滚。 |
| ClickHouse | 当前库 MergeTree 或 ReplicatedMergeTree 表的简单 `SELECT *` 查询。排序键、分区键和主键只读。 |
| MongoDB | 普通筛选结果可修改标量、嵌套值和数组元素，也可增删顶层字段。`_id` 和聚合结果只读。 |
| TDengine | 行内编辑只读。 |

MongoDB 和 ClickHouse 逐条提交，后续失败不会撤销已成功的修改。[查看写入限制与冲突处理](docs/guide.md#结果编辑)

## 连接 AI 客户端

在「设置 → MCP 客户端」勾选 Codex、Claude Code 或 AGY CLI，应用更改后重启对应客户端。

> **注册并启用后，OCE 会自动共享每个已连接且已选库的连接，包括后续连接。** MCP 默认只读，权限设置对所有客户端和共享库生效。要立即停止共享某个库，请断开对应连接。

<p align="center">
  <a href="docs/images/mcp-clients.png"><img src="docs/images/mcp-clients.png" width="444" align="middle" alt="MCP 客户端检测与注册列表"></a>
  <a href="docs/images/mcp-permissions.png"><img src="docs/images/mcp-permissions.png" width="362" align="middle" alt="MCP 默认允许读取，未开启新增、更新和删除"></a>
</p>

注册后，可以让客户端从找表开始，逐步缩小查询范围。

> 用 OCE 列出已共享的数据库。在 app 库查找 devices 表，先核对字段，再按更新时间倒序返回前 5 条记录的设备编号、站点和功率。

- **查结构和数据**　列出共享连接、搜索表、查看字段，按条件筛选、排序、计数和分页。一次批量请求可在同一库中执行最多 8 条独立查询。
- **复用模板**　保存模板时可单独允许 MCP 列出并执行。客户端只能通过模板工具运行获准的单个模板，不能读取历史或执行整组。普通查询权限另行生效。
- **控制写入**　新增、更新和删除可分别开启，每项同时授权对应的批量工具。批量新增最多 100 条，可统一或逐项更新，也可按多个 ID 删除。批量更新和删除影响所有匹配记录，建议用唯一键定位。

MCP 客户端会收到查询结果，无需配置数据库密码。切库后共享范围随之变化，后台运行时共享仍有效。[查看全部 13 个工具和调用示例](docs/mcp.md#工具)

## 本机设置与数据

- **外观**　首次启动跟随系统，之后可以在设置里切换浅色或深色。侧栏底部显示 OCE 的 CPU 和内存占用。
- **密码**　勾选「在本机记住密码」后，OCE 加密保存连接密码。新主密钥存入 macOS 钥匙串或 Windows 凭据管理器。编辑连接时，已保存的密码默认显示为圆点。点击密码框右侧的眼睛可查看明文，再次点击或切换窗口后隐藏。直接输入可替换原密码。
- **macOS 重连**　OCE 静默读取钥匙串。旧密码无法读取时，输入数据库密码默认仅本次使用。勾选「验证成功后记住密码」后，仅更新当前连接，同一份 App 重启后可直接连接。更换临时签名版本后，可能需要重新输入。
- **升级与卸载**　旧版文件密钥需要手动确认迁移。多个应用副本共用当前用户的配置。应用内卸载会清除共享配置、收藏和历史，请提前备份。[存储与迁移](docs/guide.md#使用边界) · [卸载说明](docs/guide.md#卸载)

### 资源占用

以下为 OCE v0.1.1 在 Apple M5、16 GB 内存、macOS 27.3 上的一次实测。Windows x64 版尚未测量。

| 指标 | 实测结果 |
| --- | --- |
| 下载与安装 | DMG 约 19.4 MB，安装后的 OCE.app 约 36.5 MB，不含用户数据 |
| 空闲内存 | 平均 133 MB，采样范围 97–175 MB，按进程物理内存占用统计 |
| 空闲 CPU | 平均 1.0%，单核满载按 100% 计算 |

主窗口打开，未连接数据库。启动 10 秒后开始采样，每 2 秒记录一次，持续 60 秒。运行查询、加载大量结果或打开多个标签时，占用会变化。可在左栏底部查看当前读数。

## 常用快捷键

| 操作 | macOS | Windows |
| --- | --- | --- |
| 唤起快捷查询 | `⌃⌥⌘J` | `Ctrl+Alt+J` |
| 工作台执行查询 | `⌘ Enter` | `Ctrl+Enter` |
| 快捷窗口执行 / 换行 | `Enter` / `Shift+Enter` | `Enter` / `Shift+Enter` |
| 保存收藏 | `⌘S` | `Ctrl+S` |
| 另存为收藏 | `⇧⌘S` | `Ctrl+Shift+S` |
| 搜索收藏 | `⌘P` | `Ctrl+P` |
| 查询历史 | `⌘Y` | `Ctrl+Y` |
| 恢复最近关闭的查询 | `⇧⌘T` | `Ctrl+Shift+T` |
| 接受补全 / 取消 | `Tab` / `Esc` | `Tab` / `Esc` |

在「设置 → 快捷键」点选键帽即可录制新组合。遇到冲突会保留原绑定，也可以单独恢复某一项的默认值。

## 构建与验收

在项目根目录运行对应命令。仓库提供源码，首次构建需要联网。

**macOS · Apple Silicon**　[签名、DMG 和验收](docs/build.md)

```sh
bash packaging/build.sh
open dist/OCE.app
```

本机打包默认使用 ad-hoc 临时签名，无需 Apple 签名证书。

**Windows x64**　[依赖安装和原生验收](WINDOWS.md)

```powershell
.\packaging\windows.cmd
```

脚本会在安装缺失组件前请求确认，构建成功后打印 EXE 的完整路径。Windows 版已通过交叉检查，尚待原生验收。

[使用指南](docs/guide.md) · [MCP 参考](docs/mcp.md) · [构建与验收](docs/build.md) · [图标来源](docs/build.md#图标)
