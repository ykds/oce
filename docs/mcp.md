# MCP 查询与写入

[返回首页](../README.md) · [Windows 指南](../WINDOWS.md) · [参数化收藏与多库查询](guide.md#参数化收藏与多库查询)

以下路径以 macOS 为例。Windows 使用当前用户的本地命名管道，注册时指向 `oce.exe --mcp`。

1. 将 OCE.app 放到「应用程序」或其他固定位置，打开「设置 → MCP 客户端 → 管理」。勾选需要注册的客户端，点击「应用更改」，重启对应客户端。安装新客户端后可点「重新检测」。OCE 会在获取数据库目录时检查当前应用的有效注册，不会执行发现的客户端。
2. 至少一个客户端注册并启用后，OCE 自动共享每个已连接且已选库的连接，默认只读，后续连接也会自动加入。侧栏绿色 MCP 标记只显示状态。仅浏览库列表时不共享。刷新目录或切库成功后，旧临时 ID 失效，当前库自动获得新的 ID。新建 Agent 会话，试着说「用 OCE 列出共享数据库，查找名称包含 meter 的表」。后台运行时仍可查询，断开连接、退出 OCE 或在设置中移除最后一项注册会停止相应共享。若在 OCE 外编辑了注册，请在管理面板点击「重新检测」同步状态。
3. 确认目标连接和库名后，可以说「用 OCE 查 telemetry 库 devices 集合中 site 为 A 的最新 5 条，只返回 ts 和 power」。对于有专用审计或访问要求的环境，继续使用规定的访问渠道。

## MCP 权限

在「设置 → MCP 权限」按操作选择授权。结构化工具、原生 SQL 和 MongoDB 原生命令使用相同的五组设置。执行仍受数据库类型、语法和账号权限限制。

| 选项 | 全部开启后的范围 |
|---|---|
| 查询数据 | 列出共享连接、表目录、字段，查看已共享收藏并执行，只读查询、批量查询、原生 SQL 查询与 MongoDB 聚合。原生查询可访问当前共享库内账号可读的对象，不限于已加载目录。 |
| 修改数据 | 新增、修改和删除记录，含批量、SQL 和 MongoDB 写入。读取其他表或返回写入内容时还需查询数据。 |
| 修改结构 | 创建、修改或删除表、集合、索引等。即使关闭修改数据，仍可清空表、删除表或集合，也可设置自动过期的 TTL 索引。创建含查询的视图还需查询数据。 |
| 创建和删除数据库 | 在同一实例建库，或删除当前共享的非系统库。不能主动切换数据库，新库不会自动共享。 |
| 管理表权限 | PostgreSQL 表级授权和撤销。关闭此选项不会撤回已经授予的权限。 |

**升级不扩大授权。** 旧版每项授权原样保留。原结构化 DDL 包含建删库，因此旧配置中它同时决定结构化表操作和建删库，原生 SQL 的 DDL 不包含建删库。缺少权限文件时沿用旧版只读范围，原生查询仍关闭。无法读取或解析文件时禁止所有操作。

- 「部分开启」表示只保留了该组的一部分权限。点右侧信息按钮查看当前范围。依次点击这一行可切换到全部开启、全部关闭、保留原授权。只更改其他行不会合并此组。
- 「查看可执行操作」预览当前勾选。恢复默认只选中完整的「查询数据」，包括原生 SQL 和 MongoDB 只读查询。如有新增授权，点「核对授权」查看变化，再点「确认并保存」。取消、查看详情或不做更改不会重写旧配置。

设置作用于全部客户端和所有当前及后续共享的库，不影响手动查询。权限保存在 OCE 数据目录的 `mcp-permissions.json`，随应用内卸载清理。保存后，服务端会检查后续请求和排队中的操作，已发送给数据库的语句可能继续执行。若客户端缓存了工具列表，刷新工具列表或重启客户端即可查看新增工具。

结构化数据增删改受数据库账号权限、表引擎及版本限制。仅支持目录内的单表或集合，这些工具拒绝原始 SQL、空筛选和无条件更新或删除。多个条件按 AND 匹配。SQL 会修改全部匹配行，请优先按唯一键定位。MongoDB 的 `oce_update` 和 `oce_delete` 只操作一条匹配文档，批量工具操作所有匹配文档。TDengine 同时间戳插入可能覆盖原值，UPDATE 需要服务端支持，实测 3.4.2.2.community 拒绝该语句。OCE 不会自动改成插入。ClickHouse 更新与删除使用异步 mutation，提交成功不保证数据立即可见。请求超时或连接断开后请先核实结果，避免重复写入。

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
| `oce_sql` | 传入 `connection` 和 `sql`，在当前共享库执行一条原生 SQL。按语句内容检查对应权限 |
| `oce_mongo` | 传入 `connection` 和 `command`，在当前共享的 MongoDB 库执行一条 Extended JSON 命令 |
| `oce_ddl` | 传入 connection、action 和对应的结构化参数，执行一项结构变更。详见下方操作范围 |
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

### 原生 SQL

当前权限包含原生 SQL 操作时，客户端可看到 `oce_sql`。旧版部分开启时，以「查看可执行操作」中的原生 SQL 项为准。

| 权限 | 支持范围 |
|---|---|
| 查询数据 | 单条 SELECT、JOIN、只读 CTE、分组与窗口查询、简单的 EXPLAIN SELECT。支持 PostgreSQL SHOW 参数，ClickHouse 和 TDengine 的 SHOW TABLES，以及可解析的 DESCRIBE 和 SHOW CREATE TABLE 等。 |
| 修改数据 | INSERT、UPDATE、DELETE，PostgreSQL 的 ON CONFLICT、MERGE，以及 ClickHouse 的 ALTER TABLE UPDATE / DELETE。UPDATE、DELETE 需要 WHERE，仍可能匹配全部记录。 |
| 修改结构 | 建表、删表、清空表、列和约束变更、创建与删除索引、PostgreSQL 普通视图等。PostgreSQL 索引可使用 WHERE、INCLUDE、表达式、排序、USING 和 CONCURRENTLY。建库和删库请使用单独授权的 `oce_ddl`。 |
| 管理表权限 | PostgreSQL 表级 GRANT、REVOKE。会改变其他用户的数据库权限，关闭 MCP 权限不会撤销已经生效的授权。不支持创建用户、角色成员关系和跨库授权。 |

例如，为 PostgreSQL 的文本 ID 列建立条件唯一索引，只需要完整开启「修改结构」。下面的条件排除 NULL 和空字符串。实际使用时应按业务规则和字段类型填写条件。

```json
{
  "connection": "dev",
  "sql": "CREATE UNIQUE INDEX ix_tasks_external_id ON public.tasks (external_id) WHERE external_id IS NOT NULL AND external_id <> ''"
}
```

完整开启「查询数据」后，可以直接检查索引定义。

```json
{
  "connection": "dev",
  "sql": "SELECT indexname, indexdef FROM pg_indexes WHERE schemaname = 'public' AND tablename = 'tasks' ORDER BY indexname"
}
```

- OCE 根据语法树判断操作类型，客户端不能指定类别。含 SELECT 子查询或 RETURNING 的写入，以及 UPDATE FROM、DELETE USING、MERGE 还需「查询数据」。每次只执行一条语句，拒绝脚本、事务控制、嵌套写入、SELECT INTO、跨库表名、表函数、未支持的函数及无法校验的方言。MongoDB 使用结构化工具或单独授权的 `oce_mongo`。
- 原生 SQL 可访问当前共享库中账号有权访问的对象，不受侧栏已加载表目录限制。权限适用于所有共享库和客户端。授权前请核对连接与账号，使用最小权限账号。语法检查不能替代数据库授权，也不能判断数据库已有视图、触发器或自定义类型的全部行为。
- PostgreSQL 使用独立连接，默认 Schema 为 public，查询使用只读会话。ClickHouse 查询附加只读设置，建表限本地 MergeTree、ReplacingMergeTree 和 Memory。TDengine 采用通用 SQL 解析，部分时序语法不可用。
- 请求上限 64 KiB、1024 个 SQL 词法单元，处理时限 12 秒。查询返回 `columns`、`rows`、`more`，最多 200 行、512 KiB。请在 SQL 中明确排序和分页。写入按驱动返回 `affected` 或 `submitted`，后者不保证异步操作已完成。超时或断连后先核实执行结果，避免重复提交。
- 当前 MCP 共享会在建表、删表和改表名成功后更新目录，非查询操作清除字段缓存。桌面端及其他共享连接需手动刷新。

### MongoDB 原生命令

当前权限包含 MongoDB 原生命令时，客户端可看到 `oce_mongo`。每次只能操作指定连接当前共享的 MongoDB 库。

| 权限 | 支持的命令 |
|---|---|
| 查询数据 | `find`、`aggregate`、`count`、`distinct`、`explain`（仅查询）、`listCollections`、`listIndexes`、`dbStats`、`collStats` |
| 修改数据 | `insert`、`update`、`delete`，`findAndModify` 还需查询数据权限 |
| 修改结构 | `create`、`drop`、`collMod`、`createIndexes`、`dropIndexes`。允许永久删除集合，也可通过 TTL 索引自动删除数据 |

`command` 使用原生 Extended JSON 对象，不能传 Shell 字符串。下面的查询把同一库的订单与客户关联，投影所需字段后最多返回 10 条。

```json
{
  "connection": "app",
  "command": {
    "aggregate": "orders",
    "pipeline": [
      {"$lookup": {"from": "customers", "localField": "customerId", "foreignField": "_id", "as": "customer"}},
      {"$project": {"orderId": 1, "customer.name": 1}},
      {"$limit": 10}
    ]
  }
}
```

完整开启「修改结构」即可创建条件唯一索引。以下示例仅对字符串类型且大于空字符串的外部 ID 约束唯一性。

```json
{
  "connection": "app",
  "command": {
    "createIndexes": "tasks",
    "indexes": [{
      "key": {"externalId": 1},
      "name": "uniq_external_id",
      "unique": true,
      "partialFilterExpression": {"externalId": {"$type": "string", "$gt": ""}}
    }]
  }
}
```

- 支持同库 `$lookup`、`$graphLookup`、`$unionWith`、`$facet`、窗口聚合等。外层管道最后一步允许 `$merge`（查询数据和修改数据）和 `$out`（查询数据、修改数据和修改结构全开，会替换目标集合）。目标集合须在当前目录中，使用字符串集合名。`$merge` 对象中的 `into` 也须为字符串。
- 查询可访问当前库中账号可读的普通集合。增删改针对目录内集合。更新与删除须提供非空条件，但仍可能匹配全部文档。单次最多提交 100 项写入或索引定义。创建、删除集合和创建索引成功后会同步当前共享目录。其他连接请手动刷新。
- 不接受跨库目标、系统集合操作、JavaScript、事务、外部游标、实例管理和未支持的命令、参数或管道阶段。删除整个数据库须另行授权并使用 `oce_ddl`。
- 游标命令返回 `documents` 和 `more`，最多 200 条。其他命令返回数据库结果文档，省略集群时间。结果用 Relaxed Extended JSON 表示。请求最多 64 KiB，响应最多 512 KiB，处理时限 12 秒，`maxTimeMS` 默认为 10000，允许 1 至 10000。批量写入遇错可能已部分成功，超时或断连后先核实再重试。

### 结构变更（DDL）

`oce_ddl` 按权限列出可用操作。前六项由「修改结构」控制，最后两项由「创建和删除数据库」单独控制。服务端在建立连接前和执行前均核对操作权限。

每次传入 `connection` 和一个 `action`。不接受原始 SQL、表达式、脚本或多条语句。表操作使用 `table`（MongoDB 中为集合名），已有表须在当前共享目录中。PostgreSQL 可传 `schema`，默认 `public`，禁止修改系统 Schema。标识符仅允许字母、数字、下划线和连字符，最长 256 字节，PostgreSQL 最长 63 字节。

| action | 参数与限制 |
|---|---|
| `create_table` | SQL 传 1 到 100 项 `columns`，每项含 `name` 和 `type`。PostgreSQL 可传 `primary_key` 字段数组。ClickHouse 固定使用 MergeTree，`primary_key` 作为排序键，省略时使用 `ORDER BY tuple()`。TDengine 创建普通表，首列须为 TIMESTAMP。MongoDB 创建空集合，省略列与主键。 |
| `drop_table` | 删除指定表或集合，不附加 CASCADE。 |
| `alter_table` | SQL 表每次新增或删除一列。用 `add` 传入列定义，或用 `drop` 指定列名。 |
| `truncate_table` | 清空表，限 PostgreSQL 和 ClickHouse。 |
| `create_index` | 传 `index` 名称和 `fields` 字段数组。PostgreSQL 和 MongoDB 可传 `unique: true`，支持复合索引。ClickHouse 使用单列 [minmax 跳数索引](https://clickhouse.com/docs/reference/statements/alter/skipping-index)，不主动为历史数据重建索引。TDengine 仅支持超级表的[单个标签索引](https://docs.tdengine.com/tdengine-sql/index-and-view/tagindex/)。 |
| `drop_index` | 传 `index` 名称。ClickHouse 和 MongoDB 还需传 `table`。PostgreSQL 按 Schema、TDengine 按当前库定位索引，均不传表名。 |
| `create_database` | 只需另传 `database`，在同一实例建库。不会自动切库或共享新库。MongoDB 不支持单独创建空库。 |
| `drop_database` | 只需另传 `database`，须与当前共享库名完全一致。禁止删除系统库。PostgreSQL 通过同一连接配置的 [postgres 维护库](https://www.postgresql.org/docs/current/sql-dropdatabase.html) 执行，不强制断开其他会话。成功后该共享 ID 失效。 |

列类型不区分大小写。PostgreSQL 支持 SMALLINT、INT、INTEGER、BIGINT、REAL、DOUBLE PRECISION、NUMERIC、BOOLEAN、DATE、TIMESTAMP、TIMESTAMPTZ、TEXT、VARCHAR(n)、BYTEA、UUID、JSON 和 JSONB。ClickHouse 支持 8、16、32、64 位 Int 和 UInt、Float32、Float64、Bool、String、UUID、Date 和 DateTime。TDengine 支持 TIMESTAMP、BOOL、TINYINT、SMALLINT、INT、BIGINT、FLOAT、DOUBLE、VARCHAR(n) 和 NCHAR(n)。长度 n 为正整数，实际限制取决于数据库版本。

以下是 PostgreSQL 测试库的两次独立调用。先建表，再为站点列创建索引。

```json
{"connection":"dev","action":"create_table","table":"devices","columns":[{"name":"id","type":"BIGINT"},{"name":"site","type":"TEXT"}],"primary_key":["id"]}
```

```json
{"connection":"dev","action":"create_index","table":"devices","index":"devices_site_idx","fields":["site"]}
```

数据库返回成功后工具返回 `{"submitted":true}`。当前 MCP 共享会更新表目录并清除字段缓存，工作台和其他连接需手动刷新。操作受数据库账号、引擎和版本限制。超时或断连时，先刷新目录并核对实际结果，避免重复提交。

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
