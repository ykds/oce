# MCP 查询与写入

[返回首页](../README.md) · [Windows 指南](../WINDOWS.md) · [参数化收藏与多库查询](guide.md#参数化收藏与多库查询)

以下路径以 macOS 为例。Windows 使用当前用户的本地命名管道，注册时指向 `oce.exe --mcp`。

1. 将 OCE.app 放到「应用程序」或其他固定位置，打开「设置 → MCP 客户端 → 管理」。勾选需要注册的客户端，点击「应用更改」，重启对应客户端。安装新客户端后可点「重新检测」。OCE 会在获取数据库目录时检查当前应用的有效注册，不会执行发现的客户端。
2. 至少一个客户端注册并启用后，OCE 自动共享每个已连接且已选库的连接，默认只读，后续连接也会自动加入。侧栏绿色 MCP 标记只显示状态。仅浏览库列表时不共享。刷新目录或切库成功后，旧临时 ID 失效，当前库自动获得新的 ID。新建 Agent 会话，试着说「用 OCE 列出共享数据库，查找名称包含 meter 的表」。后台运行时仍可查询，断开连接、退出 OCE 或在设置中移除最后一项注册会停止相应共享。若在 OCE 外编辑了注册，请在管理面板点击「重新检测」同步状态。
3. 确认目标连接和库名后，可以说「用 OCE 查 telemetry 库 devices 集合中 site 为 A 的最新 5 条，只返回 ts 和 power」。对于有专用审计或访问要求的环境，继续使用规定的访问渠道。

## MCP 权限

打开「设置 → MCP 权限」。首次安装或从旧版本升级时，连接列表、表目录、字段详情、查询和批量查询默认全部勾选。新增、更新、删除默认关闭，可独立开启。每项同时授权对应的单项和批量工具，升级后已开启的写权限也会生效。批量写入不需要查询或批量查询权限。关闭查询会同时关闭批量查询。选择「恢复默认」后保存可回到只读状态。

设置作用于全部客户端和所有当前及后续共享的库，不影响手动查询。权限保存在 OCE 数据目录的 `mcp-permissions.json`，随应用内卸载清理。保存后，服务端会检查后续请求和排队中的操作，已发送给数据库的语句可能继续执行。若客户端缓存了工具列表，刷新工具列表或重启客户端即可查看新增工具。

写操作受数据库账号权限、表引擎及版本限制。仅支持目录内的单表或集合，拒绝原始 SQL、空筛选和无条件更新或删除。多个条件按 AND 匹配。SQL 会修改全部匹配行，请优先按唯一键定位。MongoDB 的 `oce_update` 和 `oce_delete` 只操作一条匹配文档，批量工具操作所有匹配文档。TDengine 同时间戳插入可能覆盖原值，UPDATE 需要服务端支持，实测 3.4.2.2.community 拒绝该语句。OCE 不会自动改成插入。ClickHouse 更新与删除使用异步 mutation，提交成功不保证数据立即可见。请求超时或连接断开后请先核实结果，避免重复写入。

## 客户端检测与注册

检测范围包括系统和用户的「应用程序」目录、PATH、Homebrew、常见本地命令目录与 Node 版本管理器。未找到应用或命令的客户端不能新增注册。悬停可核对实际路径。检测不代表客户端已加载配置，自定义安装目录、非默认配置或组织策略可能影响使用。

| 客户端 | macOS 默认用户配置 |
|---|---|
| Codex | `~/.codex/config.toml` |
| Claude Code | `~/.claude.json` |
| AGY CLI | `~/.gemini/config/mcp_config.json` |

AGY CLI 仅检测可执行的 `agy` 命令。它与 Antigravity 桌面版共用全局 MCP 配置，注册和移除可能同时影响两端。旧版其他客户端的注册不参与自动共享判断。升级时保留这些配置，确认卸载 OCE 时仍会清理属于当前副本的旧注册。客户端列表仅管理注册，不限制哪些本地进程可以调用已开启的服务。

每个选中的客户端使用同一份 `OCE.app/Contents/MacOS/oce --mcp`。勾选「其他副本」会将原启动路径更新到当前应用。同名冲突、无法解析或符号链接配置会保留原样。已注册和已检测是两个独立状态，单个客户端失败时其他项仍可完成。

## 客户端权限与旧版规则

注册、更新和移除 MCP 只修改 OCE 的注册信息，保留客户端原有的沙箱、审批设置和目录规则。OCE 不再添加目录保护规则。通信入口 `OCE-mcp.sock` 仍限制为当前用户。MCP 子进程从 OCE 获取工具权限，无需打开凭据目录。无共享连接时工具列表按默认只读展示，实际操作仍须通过 OCE 校验。

升级不会自动撤回旧规则。「设置 → MCP 客户端 → 管理」仅在发现旧版文件密钥、可撤回的旧规则或需要检查的记录时显示相应提示，处理完自动隐藏。即使已经取消注册，也可单独撤回。应用内确认卸载时仍会清理旧版 OCE 添加且仍匹配的规则。

## 工具

| 工具 | 用途 |
|---|---|
| `oce_favorites` | 传入 connection，列出此库允许 MCP 使用的模板编号、名称及参数名 |
| `oce_run_favorite` | 传入 connection、id、params，使用与 oce_query 相同的权限、目录检查与结果限制 |
| `oce_insert` | 新增单条记录，传入 connection、table、values |
| `oce_update` | 更新匹配记录，传入 connection、table、非空等值 filter 和 values |
| `oce_delete` | 删除匹配记录，传入 connection、table、非空等值 filter |
| `oce_insert_many` | 用 `rows` 数组向同一张表或集合批量新增 |
| `oce_update_many` | 用 `filter` 和 `values` 统一更新，或用 `updates` 逐项更新 |
| `oce_delete_many` | 删除非空 `filter` 匹配的全部记录，可用 `$in` 指定多个 ID |
| `oce_connections` | 列出当前共享的连接名、库名、别名、类型和临时 ID，重新授权后 ID 更新 |
| `oce_tables` | 搜索已加载的目录，支持 `search` 和 `offset`，每批最多 100 个，包括目录内的系统对象 |
| `oce_describe` | 查询字段名、类型和可用的注释。MongoDB 根据前 8 条文档推断顶层字段，可能遗漏稀有字段。传 `refresh: true` 可强制刷新 |
| `oce_batch` | 在同一库中依次执行 1 到 8 条独立查询，按顺序返回结果或单项错误。整批共用 12 秒超时和 512 KiB 结果上限 |
| `oce_query` | 查询单表或集合，支持筛选、字段、排序、计数和分页。默认 30 条，最多 200 条，结果上限 512 KiB，单次处理超时 12 秒 |

所有需要 `connection` 的工具均可直接使用 `连接名/库名` 或唯一的库名，无需先列出连接。名称需精确匹配。重名时使用临时 ID。形似 ID 的 24 位十六进制库名需使用完整别名。别名会按当前共享列表解析，若需锁定特定会话请使用临时 ID。

字段缓存按授权、Schema 和表隔离，有效期 5 分钟。每个授权最多保留 32 份结构，超过 64 KiB 的单份结构不缓存。撤销授权同时释放缓存。业务查询结果不缓存。

### 批量写入

每次请求指定同一组 `connection`、`table` 和可选的 `schema`。整批共享 64 KiB 请求上限和 12 秒处理时间。`rows`、`updates` 和每个 `$in` 数组各限 1 到 100 项。**限制的是输入项数，单个条件也可能匹配超过 100 条记录。** 建议先用查询核对范围。

用 `oce_insert_many` 插入多条记录。SQL 各行字段须一致，顺序可不同。MongoDB 允许各文档字段不同。

```json
{"connection":"dev","table":"devices","rows":[{"id":1,"site":"A"},{"id":2,"site":"B"}]}
```

用 `oce_update_many` 统一修改。批量更新和删除的每个筛选字段支持等值或 `$in`，多个字段取 AND。MongoDB 的 ObjectId 写作 `{"$oid":"507f1f77bcf86cd799439011"}`，也可放入 `$in`。

```json
{"connection":"dev","table":"devices","filter":{"id":{"$in":[1,2]}},"values":{"active":true}}
```

也可以给 `oce_update_many` 传 `updates`，此时不能再传顶层 `filter` 或 `values`。每项修改全部匹配记录，条件重叠时同一条记录可能被多次修改。

```json
{"connection":"dev","table":"devices","updates":[
  {"filter":{"id":1},"values":{"site":"C"}},
  {"filter":{"id":2},"values":{"site":"D"}}
]}
```

用 `oce_delete_many` 删除指定 ID 中同时符合站点条件的记录。TDengine 使用 `$in` 删除时只能指定时间戳字段，OCE 逐个时间戳执行等值删除。

```json
{"connection":"dev","table":"devices","filter":{"id":{"$in":[1,2]},"site":"C"}}
```

OCE 先校验整批参数。数据库返回影响行数时用 `affected` 表示，MongoDB 更新另有 `matched`。ClickHouse 等无法确认行数时只返回 `submitted: true`。多条语句按输入顺序执行，`results` 按顺序列出结果，合计影响行数可能重复计算同一行。

批量操作不保证原子性。逐项执行遇错停止，已提交的操作不会自动回滚。错误中 `failed_index` 从 0 开始，`skipped` 表示后续未执行的项数，`results` 只含此前成功返回的结果。MongoDB 有序插入遇到明确的单项错误时返回已插入数量及失败位置。超时、断连或结果不明时先核实数据，避免整批重试。

### 查询示例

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
