use crate::{
    config::{Engine::*, Profile},
    sql::quote,
};
use anyhow::{Result, ensure};
use futures_util::TryStreamExt;
use serde_json::Value;
use std::time::Duration;
const MAX: usize = 1000;
const BYTES: usize = 16 * 1024 * 1024;
#[derive(Default)]
pub struct Grid {
    pub cols: Vec<String>,
    pub target: Option<crate::edit::write::Target>,
    pub rows: Vec<Vec<Option<String>>>,
    pub limited: bool,
    pub next_catalog: Option<TdPage>,
    pub message: String,
    size: usize,
    metadata: bool,
}
impl Grid {
    fn new(metadata: bool) -> Self {
        Self {
            metadata,
            ..Default::default()
        }
    }
    fn push(&mut self, row: Vec<Option<String>>) -> bool {
        if self.metadata {
            self.rows.push(row);
            return true;
        }
        self.size += row
            .iter()
            .map(|v| v.as_ref().map_or(0, String::len) + 24)
            .sum::<usize>();
        if self.rows.len() >= MAX || self.size > BYTES {
            self.limited = true;
            return false;
        }
        self.rows.push(row);
        true
    }
    fn json(&mut self, v: &Value) -> Result<bool> {
        Ok(self.push(
            v.as_array()
                .ok_or_else(|| anyhow::anyhow!("无效行"))?
                .iter()
                .map(|x| match x {
                    Value::Null => None,
                    Value::String(s) => Some(s.clone()),
                    v => Some(v.to_string()),
                })
                .collect(),
        ))
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TdPage {
    Stables(usize),
    Tables(usize),
}

impl TdPage {
    fn first(p: &Profile) -> Self {
        if matches!(p.db.as_str(), "information_schema" | "performance_schema") {
            Self::Tables(0)
        } else {
            Self::Stables(0)
        }
    }

    pub fn sql(self, p: &Profile) -> String {
        let (field, source, offset) = match self {
            Self::Stables(n) => ("stable_name", "ins_stables", n),
            Self::Tables(n) => ("table_name", "ins_tables", n),
        };
        let db = p.db.replace('\\', "\\\\").replace('\'', "\\'");
        format!(
            "SELECT {field} FROM information_schema.{source} WHERE db_name='{db}' ORDER BY {field} LIMIT {} OFFSET {offset}",
            crate::paging::SIZE + 1
        )
    }

    fn finish(self, grid: &mut Grid) {
        let size = crate::paging::SIZE;
        if grid.rows.len() > size {
            grid.rows.truncate(size);
            grid.next_catalog = Some(match self {
                Self::Stables(n) => Self::Stables(n + size),
                Self::Tables(n) => Self::Tables(n + size),
            });
        } else if matches!(self, Self::Stables(_)) {
            // Even a limited ins_tables query can sort millions of child tables.
            grid.next_catalog = Some(Self::Tables(0));
        }
    }
}

pub fn catalog(p: &Profile) -> String {
    if p.db.is_empty() {
        return databases(p);
    }
    let query = match p.engine {
        Postgres => {
            "SELECT table_schema,table_name FROM information_schema.tables ORDER BY table_schema <> 'public', table_schema IN ('pg_catalog','information_schema'),1,2"
        }
        ClickHouse => {
            "SELECT database,name FROM system.tables WHERE database=currentDatabase() ORDER BY name"
        }
        MongoDB => "",
        TDengine => return TdPage::first(p).sql(p),
    };
    query.into()
}
pub fn databases(p: &Profile) -> String {
    if p.engine == Postgres {
        "SELECT datname FROM pg_database WHERE datallowconn AND has_database_privilege(datname, 'CONNECT') ORDER BY datistemplate,datname"
            .into()
    } else {
        "SHOW DATABASES".into()
    }
}
pub fn describe(p: &Profile, s: &str, t: &str) -> String {
    match p.engine {
        Postgres => format!(
            "SELECT
    column_name,
    data_type,
    is_nullable,
    column_default
FROM information_schema.columns
WHERE table_schema = '{}'
  AND table_name = '{}'
ORDER BY ordinal_position",
            s.replace("'", "''"),
            t.replace("'", "''")
        ),
        MongoDB => "{}".into(),
        _ => format!("DESCRIBE `{}`", t.replace('\\', "\\\\").replace('`', "``")),
    }
}
pub fn preview(p: &Profile, schema: &str, table: &str) -> String {
    match p.engine {
        Postgres => format!("SELECT *\nFROM {}.{}", quote(schema), quote(table)),
        MongoDB => "{}".into(),
        _ => format!(
            "SELECT *\nFROM `{}`",
            table.replace('\\', "\\\\").replace('`', "``")
        ),
    }
}
pub mod settings;
pub enum Request {
    Settings(settings::Section),
    Catalog,
    Columns,
    More(TdPage),
    Probe,
    Query,
    Page(usize),
}

pub fn verification(p: &Profile) -> (String, Request) {
    if p.engine == TDengine {
        (String::new(), Request::Probe)
    } else {
        (catalog(p), Request::Catalog)
    }
}

#[cfg(test)]
async fn run(p: Profile, sql: String, collection: String, meta: bool) -> Result<Grid> {
    execute(
        p,
        sql,
        collection,
        if meta {
            Request::Catalog
        } else {
            Request::Query
        },
    )
    .await
}

pub async fn execute(
    p: Profile,
    mut sql: String,
    collection: String,
    request: Request,
) -> Result<Grid> {
    let meta = matches!(
        request,
        Request::Catalog | Request::More(_) | Request::Columns
    );
    let probe = matches!(request, Request::Probe) && p.engine == TDengine;
    let offset = if let Request::Page(offset) = request {
        if p.engine != MongoDB {
            let body = sql.trim_end().trim_end_matches(';');
            sql = format!("{body}\nLIMIT {} OFFSET {offset}", crate::paging::SIZE + 1);
        }
        Some(offset)
    } else {
        None
    };
    p.validate()?;
    ensure!(
        !p.db.is_empty() || probe || (meta && sql == databases(&p)),
        "请先选择数据库"
    );
    if let Request::Settings(section) = request {
        return settings::read(&p, &sql, &collection, section).await;
    }
    match p.engine {
        #[cfg(feature = "mirror")]
        Postgres | MongoDB
            if p.id == "demo"
                && p.host == "127.0.0.1"
                && ((p.engine == Postgres && std::env::var_os("OCE_SCHEMA_FIXTURE").is_some())
                    || (p.engine == MongoDB
                        && std::env::var_os("OCE_MONGO_FIXTURE").is_some())) =>
        {
            // Reuse the local HTTP fixture to exercise the result UI without a live server.
            let mut fixture = p;
            if fixture.engine == MongoDB
                && let Some(skip) = offset
            {
                sql = serde_json::json!({"filter":sql,"skip":skip,"limit":crate::paging::SIZE+1})
                    .to_string();
            }
            fixture.engine = ClickHouse;
            let mut g = http(&fixture, &sql, meta).await?;
            if !meta && std::env::var_os("OCE_MONGO_FIXTURE").is_some() {
                g.target = Some(crate::edit::write::Target {
                    table: collection,
                    ..Default::default()
                });
            }
            Ok(g)
        }
        Postgres => pg(&p, &sql, meta).await,
        MongoDB => mongo(&p, &collection, &sql, meta, offset).await,
        TDengine => {
            async fn query(p: &Profile, q: &str, meta: bool) -> Result<Grid> {
                if p.ws {
                    ws(p, q, meta).await
                } else {
                    http(p, q, meta).await
                }
            }
            if probe {
                return query(&p, "SELECT SERVER_VERSION()", false).await;
            }
            let page = match request {
                Request::More(page) => page,
                Request::Catalog if sql != databases(&p) => TdPage::first(&p),
                _ => return query(&p, &sql, meta).await,
            };
            let mut grid = query(&p, &sql, true).await?;
            page.finish(&mut grid);
            Ok(grid)
        }
        _ => http(&p, &sql, meta).await,
    }
}
async fn pg(p: &Profile, q: &str, meta: bool) -> Result<Grid> {
    let (client, _guard) = pg_connect(p, false).await?;
    let mut g = pg_read(&client, q, meta).await?;
    if !meta
        && !g.rows.is_empty()
        && q.trim_start().to_ascii_lowercase().starts_with("select")
        && crate::sql::read_query(q, false)
    {
        g.target = crate::edit::write::pg_target(&client, q, &g).await.ok();
    }
    Ok(g)
}
pub struct Guard(tokio::task::AbortHandle);
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.abort()
    }
}
pub async fn pg_connect(p: &Profile, readonly: bool) -> Result<(tokio_postgres::Client, Guard)> {
    use tokio_postgres::{Config, config::SslMode};
    let mut c = Config::new();
    for (host, port) in p.endpoints() {
        c.host(host).port(port);
    }
    if !p.cluster.extra.is_empty() {
        c.connect_timeout(Duration::from_secs(3));
        // MCP starts in read-only mode, so SHOW transaction_read_only cannot identify a primary.
        if !readonly {
            c.target_session_attrs(tokio_postgres::config::TargetSessionAttrs::ReadWrite);
        }
    }
    c.user(&p.user)
        .ssl_mode(if p.tls {
            SslMode::Require
        } else {
            SslMode::Disable
        })
        .options(if readonly {
            "-c statement_timeout=10000 -c default_transaction_read_only=on"
        } else {
            "-c statement_timeout=60000"
        });
    if !p.password.is_empty() {
        c.password(&p.password);
    }
    // PostgreSQL requires a startup database even when browsing the server.
    let tls = postgres_native_tls::MakeTlsConnector::new(native_tls::TlsConnector::new()?);
    let mut candidates = if p.db.is_empty() {
        vec!["postgres", p.user.as_str(), "template1"]
    } else {
        vec![p.db.as_str()]
    };
    candidates.retain(|n| !n.is_empty());
    candidates.dedup();
    let mut names = candidates.into_iter().peekable();
    let (client, conn) = loop {
        let name = names.next().unwrap();
        match c.dbname(name).connect(tls.clone()).await {
            Err(e)
                if names.peek().is_some()
                    && matches!(e.code().map(|x| x.code()), Some("3D000" | "42501")) =>
            {
                continue;
            }
            result => break result?,
        }
    };
    let worker = tokio::spawn(conn);
    Ok((client, Guard(worker.abort_handle())))
}
pub async fn pg_read(client: &tokio_postgres::Client, q: &str, meta: bool) -> Result<Grid> {
    use tokio_postgres::SimpleQueryMessage::*;
    let mut g = Grid::new(meta);
    let stream = client.simple_query_raw(q).await?;
    tokio::pin!(stream);
    while let Some(m) = stream.try_next().await? {
        match m {
            RowDescription(cols) => g.cols = cols.iter().map(|c| c.name().into()).collect(),
            Row(row) => {
                if !g.push(
                    (0..row.len())
                        .map(|i| row.get(i).map(String::from))
                        .collect(),
                ) {
                    break;
                }
            }
            CommandComplete(n) => g.message = format!("{n} 行"),
            _ => (),
        }
    }
    Ok(g)
}
async fn http(p: &Profile, q: &str, meta: bool) -> Result<Grid> {
    let client = http_client(p)?;
    let mut g = http_read(&client, p, q, meta).await?;
    #[cfg(feature = "mirror")]
    if p.id == "demo" {
        if !meta && std::env::var_os("EDIT_CHECK").is_some() && g.cols.len() == 2 {
            g.target = Some(crate::edit::write::Target {
                table: "devices".into(),
                keys: vec![0],
                types: vec!["UInt32".into(), "String".into()],
                ..Default::default()
            });
        }
        return Ok(g);
    }
    if !meta
        && p.engine == ClickHouse
        && !g.rows.is_empty()
        && crate::sql::read_query(q, false)
        && let Some(table) = crate::edit::write::ch_table(q)
    {
        g.target = crate::edit::write::ch_target(&client, p, table, &g)
            .await
            .ok();
    }
    Ok(g)
}
pub fn http_client(p: &Profile) -> Result<reqwest::Client> {
    // Resolve database hosts locally, including short names using DNS search domains.
    let mut builder = reqwest::Client::builder().no_proxy();
    if !p.cluster.extra.is_empty() {
        builder = builder.connect_timeout(Duration::from_secs(3));
    }
    Ok(builder
        .pool_max_idle_per_host(1)
        .pool_idle_timeout(Duration::from_secs(90))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}
pub async fn http_read(client: &reqwest::Client, p: &Profile, q: &str, meta: bool) -> Result<Grid> {
    http_sql(client, p, q, meta, false).await
}

pub async fn http_sql(
    client: &reqwest::Client,
    p: &Profile,
    q: &str,
    meta: bool,
    readonly: bool,
) -> Result<Grid> {
    let ch = p.engine == ClickHouse;
    let mut nodes = p.http_nodes().into_iter().peekable();
    let mut res = loop {
        let (host, port) = nodes.next().unwrap();
        let mut url = reqwest::Url::parse(&format!(
            "{}://{}:{}/",
            if p.tls { "https" } else { "http" },
            host,
            port
        ))?;
        if ch {
            if !p.db.is_empty() {
                url.query_pairs_mut().append_pair("database", &p.db);
            }
            if readonly {
                url.query_pairs_mut().append_pair("readonly", "1");
            }
            url.query_pairs_mut()
                .append_pair("default_format", "JSONCompactEachRowWithNamesAndTypes")
                .append_pair("max_execution_time", "60");
        } else {
            let mut path = url.path_segments_mut().unwrap();
            path.extend(["rest", "sql"]);
            if !p.db.is_empty() {
                path.push(&p.db);
            }
        }
        match client
            .post(url)
            .basic_auth(&p.user, Some(&p.password))
            .body(q.to_owned())
            .send()
            .await
        {
            // Once the server could have received SQL, never replay it on another node.
            Err(e) if e.is_connect() && nodes.peek().is_some() => continue,
            result => break result?,
        }
    };
    if res.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(crate::auth::AuthRequired.into());
    }
    let mut buf = vec![];
    let mut g = Grid::new(meta);
    let mut line = 0;
    while let Some(bytes) = res.chunk().await? {
        ensure!(buf.len() + bytes.len() <= BYTES, "响应过大，请添加 LIMIT");
        buf.extend_from_slice(&bytes);
        if ch && res.status().is_success() {
            let mut i = 0;
            while let Some(n) = buf[i..].iter().position(|b| *b == 10) {
                let row = &buf[i..i + n];
                i += n + 1;
                if row.is_empty() {
                    continue;
                }
                let v: Value = serde_json::from_slice(row).map_err(|_| {
                    anyhow::anyhow!("{}", String::from_utf8_lossy(&row[..row.len().min(500)]))
                })?;
                if line == 0 {
                    g.cols = serde_json::from_value(v)?
                } else if line > 1 && !g.json(&v)? {
                    return Ok(g);
                }
                line += 1;
            }
            buf.drain(..i);
        }
    }
    if ch
        && !res.status().is_success()
        && String::from_utf8_lossy(&buf).contains("AUTHENTICATION_FAILED")
    {
        return Err(crate::auth::AuthRequired.into());
    }
    ensure!(
        res.status().is_success(),
        "{} {}",
        res.status(),
        String::from_utf8_lossy(&buf[..buf.len().min(500)])
    );
    if ch {
        ensure!(buf.is_empty(), "不支持该 FORMAT 或响应不完整");
        return Ok(g);
    }
    let v: Value = serde_json::from_slice(&buf)?;
    if matches!(
        v["code"].as_i64(),
        Some(3 | 0x357 | 0x208 | 0x2611 | 0x2648)
    ) {
        return Err(crate::auth::AuthRequired.into());
    }
    ensure!(v["code"] == 0, "{}", v["desc"]);
    if let Some(cols) = v["column_meta"].as_array() {
        g.cols = cols
            .iter()
            .map(|c| c[0].as_str().unwrap_or("").into())
            .collect()
    }
    if let Some(rows) = v["data"].as_array() {
        for r in rows {
            if meta {
                let name = r[0]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("目录缺少名称"))?;
                g.push(vec![Some(name.to_owned())]);
            } else if !g.json(r)? {
                break;
            }
        }
    }
    Ok(g)
}
pub fn mongo_client(p: &Profile) -> Result<mongodb::Client> {
    use mongodb::{
        Client,
        options::{ClientOptions, Credential, ServerAddress},
    };
    let mut o = ClientOptions::default();
    use crate::nodes::ReadMode;
    use mongodb::options::{ReadPreference, SelectionCriteria};
    o.hosts = p
        .endpoints()
        .map(|(host, port)| ServerAddress::Tcp {
            host: host.to_owned(),
            port: Some(port),
        })
        .collect();
    if !p.cluster.replica_set.is_empty() {
        o.repl_set_name = Some(p.cluster.replica_set.clone());
    }
    o.selection_criteria = Some(SelectionCriteria::ReadPreference(match p.cluster.read {
        ReadMode::Primary => ReadPreference::Primary,
        ReadMode::PrimaryPreferred => ReadPreference::PrimaryPreferred { options: None },
        ReadMode::SecondaryPreferred => ReadPreference::SecondaryPreferred { options: None },
        ReadMode::Secondary => ReadPreference::Secondary { options: None },
        ReadMode::Nearest => ReadPreference::Nearest { options: None },
    }));
    o.server_selection_timeout = Some(Duration::from_secs(8));
    if p.tls {
        o.tls = Some(mongodb::options::Tls::Enabled(Default::default()))
    }
    if !p.user.is_empty() {
        o.credential = Some(
            Credential::builder()
                .source(p.auth.clone())
                .username(p.user.clone())
                .password(p.password.clone())
                .build(),
        )
    }
    Ok(Client::with_options(o)?)
}
async fn mongo(
    p: &Profile,
    table: &str,
    q: &str,
    meta: bool,
    offset: Option<usize>,
) -> Result<Grid> {
    use mongodb::bson::{Bson, Document};
    let client = mongo_client(p)?;
    let mut g = Grid::new(meta);
    if meta {
        g.cols.push("Collection".into());
        for n in if q == "SHOW DATABASES" {
            client.list_database_names().await?
        } else {
            client.database(&p.db).list_collection_names().await?
        } {
            if !g.push(vec![Some(n)]) {
                break;
            }
        }
        return Ok(g);
    }
    ensure!(!table.is_empty(), "请选择集合");
    let c = client.database(&p.db).collection::<Document>(table);
    let document = |v: &Value| -> Result<Document> {
        Ok(Document::try_from(
            v.as_object()
                .ok_or_else(|| anyhow::anyhow!("需要 JSON 对象"))?
                .clone(),
        )?)
    };
    let val: Value = serde_json::from_str(q)?;
    let mut cursor = if val.is_array() {
        let mut stages = val
            .as_array()
            .unwrap()
            .iter()
            .map(|v| document(v))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(offset) = offset {
            if offset > 0 {
                stages.push(mongodb::bson::doc! {"$skip": offset as i64});
            }
            stages.push(mongodb::bson::doc! {"$limit": (crate::paging::SIZE+1) as i64});
        }
        c.aggregate(stages)
            .batch_size(50)
            .max_time(Duration::from_secs(60))
            .await?
    } else {
        g.target = Some(crate::edit::write::Target {
            table: table.to_owned(),
            ..Default::default()
        });
        c.find(document(&val)?)
            .skip(offset.unwrap_or(0) as u64)
            .limit(
                (if offset.is_some() {
                    crate::paging::SIZE
                } else {
                    MAX
                }) as i64
                    + 1,
            )
            .batch_size(50)
            .max_time(Duration::from_secs(60))
            .await?
    };
    g.cols.push("Document".into());
    while let Some(doc) = cursor.try_next().await? {
        if !g.push(vec![Some(
            Bson::Document(doc).into_canonical_extjson().to_string(),
        )]) {
            break;
        }
    }
    Ok(g)
}
async fn ws(p: &Profile, q: &str, meta: bool) -> Result<Grid> {
    ws_read(&ws_connect(p).await?, q, meta).await
}
pub async fn ws_connect(p: &Profile) -> Result<taos::Taos> {
    let mut nodes = p.endpoints().peekable();
    loop {
        let (host, port) = nodes.next().unwrap();
        let attempt = ws_node(p, host, port);
        if p.cluster.extra.is_empty() {
            return attempt.await;
        }
        match tokio::time::timeout(Duration::from_secs(3), attempt).await {
            Ok(Ok(conn)) => return Ok(conn),
            Ok(Err(e)) if crate::auth::authentication_error(&e) => return Err(e),
            result if nodes.peek().is_none() => return result?,
            _ => continue,
        }
    }
}
async fn ws_node(p: &Profile, host: &str, port: u16) -> Result<taos::Taos> {
    use taos::{AsyncQueryable, AsyncTBuilder, Dsn, TaosBuilder};
    let mut d: Dsn = format!("{}://{}:{}", if p.tls { "wss" } else { "ws" }, host, port).parse()?;
    d.username = Some(p.user.clone());
    d.password = Some(p.password.clone());
    if !p.db.is_empty() {
        d.subject = Some(p.db.clone())
    }
    let conn = TaosBuilder::from_dsn(d)?.build().await?;
    // The WebSocket driver opens lazily. Probe before handing off the user statement.
    if !p.cluster.extra.is_empty() {
        conn.query("SELECT 1").await?;
    }
    Ok(conn)
}
pub async fn ws_read(conn: &taos::Taos, q: &str, meta: bool) -> Result<Grid> {
    use taos::{AsyncFetchable, AsyncQueryable};
    let mut rs = conn.query(q).await?;
    let mut g = Grid::new(meta);
    g.cols = rs.fields().iter().map(|f| f.name().into()).collect();
    let mut rows = rs.rows();
    while let Some(row) = rows.try_next().await? {
        let mut r = vec![];
        for (_, v) in row.into_iter().take(if meta { 1 } else { usize::MAX }) {
            r.push(if v.is_null() {
                None
            } else {
                Some(v.to_string()?)
            })
        }
        if !g.push(r) {
            break;
        }
    }
    Ok(g)
}
#[test]
fn precision() {
    let mut g = Grid::default();
    g.json(&serde_json::from_str("[null,\"\",18446744073709551615]").unwrap())
        .unwrap();
    assert_eq!(
        g.rows[0],
        vec![
            None,
            Some(String::new()),
            Some("18446744073709551615".into())
        ]
    );
}
#[tokio::test]
#[ignore = "isolated containers via tests/live.sh"]
async fn live() -> Result<()> {
    let mut failed = vec![];
    for (kind, key, ws) in [
        (Postgres, "PG", false),
        (ClickHouse, "CH", false),
        (MongoDB, "MG", false),
        (TDengine, "TD1", false),
        (TDengine, "TD1", true),
        (TDengine, "TD2", false),
        (TDengine, "TD2", true),
    ] {
        let port = std::env::var(key)?;
        let mut p = kind.new_profile();
        p.port = port.parse()?;
        p.host = "127.0.0.1".into();
        p.ws = ws;
        if kind == TDengine {
            p.password = std::env::var("TD_PASS")?
        }
        if kind != TDengine {
            p.password = std::env::var("OCE_FIXTURE_TOKEN")?;
        }
        if kind == MongoDB {
            p.user = "demo".into();
        }
        let test = async {
            let mut no_password = p.clone();
            no_password.password.clear();
            let err = run(no_password, catalog(&p), String::new(), true)
                .await
                .err()
                .ok_or_else(|| anyhow::anyhow!("expected authentication challenge"))?;
            ensure!(
                crate::auth::authentication_error(&err),
                "missing password not recognized: {err:#}"
            );
            let mut wrong = p.clone();
            wrong.password = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
                .to_string();
            let err = run(wrong, catalog(&p), String::new(), true)
                .await
                .err()
                .ok_or_else(|| anyhow::anyhow!("expected rejected password"))?;
            ensure!(
                crate::auth::authentication_error(&err),
                "rejected password not recognized: {err:#}"
            );
            if kind == TDengine {
                let probe =
                    execute(p.clone(), String::new(), String::new(), Request::Probe).await?;
                ensure!(probe.rows.len() == 1, "missing server version");
            }
            let meta = run(p.clone(), catalog(&p), String::new(), true).await?;
            p.db = match kind {
                Postgres => "postgres",
                ClickHouse => "system",
                MongoDB => "admin",
                TDengine => "information_schema",
            }
            .into();
            ensure!(
                meta.rows.iter().any(|r| r[0].as_ref() == Some(&p.db)),
                "missing database"
            );
            let objects = run(p.clone(), catalog(&p), String::new(), true).await?;
            ensure!(!objects.rows.is_empty(), "missing objects");
            if kind == ClickHouse {
                let data = run(
                    p.clone(),
                    "SELECT number FROM numbers(1000000)".into(),
                    String::new(),
                    false,
                )
                .await?;
                ensure!(data.rows.len() == MAX && data.limited, "ClickHouse limit");
            }
            if kind == Postgres {
                let data = run(
                    p.clone(),
                    "SELECT generate_series(1,1000000)".into(),
                    String::new(),
                    false,
                )
                .await?;
                ensure!(data.rows.len() == MAX && data.limited, "PG limit");
            }
            let q = match kind {
                MongoDB => "{}",
                TDengine => "select server_version()",
                _ => "SELECT 1",
            };
            let g = run(p.clone(), q.into(), "empty".into(), false).await?;
            if kind != MongoDB {
                ensure!(!g.rows.is_empty(), "no result");
            }
            if kind == TDengine {
                let version = g.rows[0][0].as_deref().unwrap_or_default();
                ensure!(
                    version.starts_with(if key == "TD1" { "3.0.5.0" } else { "3.4.2.2" }),
                    "unexpected {version}"
                );
            }
            if kind == MongoDB {
                run(p.clone(), "[]".into(), "empty".into(), false).await?;
            }
            if kind != MongoDB {
                // Reserve a loopback port without listening so the first node refuses connections.
                let offline = tokio::net::TcpSocket::new_v4()?;
                offline.bind("127.0.0.1:0".parse()?)?;
                p.import_nodes(&format!("{},{}", offline.local_addr()?, p.addresses()))?;
                let fallback = run(p.clone(), q.into(), String::new(), false).await?;
                ensure!(fallback.rows == g.rows, "fallback query mismatch");
            }
            println!("{key} ws={ws} {:?}", g.rows.first());
            Ok::<_, anyhow::Error>(())
        };
        match tokio::time::timeout(Duration::from_secs(18), test).await {
            Ok(Ok(())) => (),
            other => failed.push(format!("{key} ws={ws} {other:?}")),
        }
    }
    ensure!(failed.is_empty(), "{failed:?}");
    Ok(())
}
#[test]
fn td_catalog_lookahead_is_not_displayed_or_skipped() {
    for (page, next) in [
        (TdPage::Stables(0), TdPage::Stables(200)),
        (TdPage::Tables(200), TdPage::Tables(400)),
    ] {
        for n in [0, 199, 200, 201] {
            let mut grid = Grid::new(true);
            grid.rows = (0..n).map(|i| vec![Some(i.to_string())]).collect();
            page.finish(&mut grid);
            assert_eq!(grid.rows.len(), n.min(200));
            let expected = match page {
                _ if n > 200 => Some(next),
                TdPage::Stables(_) => Some(TdPage::Tables(0)),
                TdPage::Tables(_) => None,
            };
            assert_eq!(grid.next_catalog, expected);
        }
    }
}

#[test]
fn td_catalog_is_bounded() {
    let mut p = TDengine.new_profile();
    p.db = "hps".into();
    let sql = catalog(&p);
    assert!(sql.contains("ins_stables"), "{sql}");
    assert!(sql.ends_with("LIMIT 201 OFFSET 0"));
    p.db = "information_schema".into();
    assert!(catalog(&p).contains("ins_tables"));
}

#[test]
fn optional_database_lists_visible_databases() {
    for kind in [Postgres, ClickHouse, MongoDB, TDengine] {
        let mut p = kind.new_profile();
        assert!(p.db.is_empty());
        assert!(p.validate().is_ok());
        assert_eq!(catalog(&p), databases(&p));
        p.db = "analytics".into();
        assert_ne!(catalog(&p), databases(&p));
    }
}

#[test]
fn large_directory_does_not_truncate_queries_still_do() {
    let mut catalog = Grid::new(true);
    let mut query = Grid::default();
    for i in 0..=MAX {
        assert!(catalog.push(vec![Some(i.to_string())]));
        assert_eq!(query.push(vec![Some(i.to_string())]), i < MAX);
    }
    assert_eq!(catalog.rows.len(), MAX + 1);
    assert!(query.limited);
}

#[cfg(test)]
mod cluster_tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    #[test]
    fn rotation_is_per_profile_and_shared_with_clones() {
        let mut p = ClickHouse.new_profile();
        p.import_nodes("ch1,ch2,ch3").unwrap();
        assert_eq!(p.http_nodes()[0].0, "ch1");
        assert_eq!(p.clone().http_nodes()[0].0, "ch2");
        assert_eq!(p.http_nodes()[0].0, "ch3");
        assert_eq!(p.http_nodes()[0].0, "ch1");
        p.engine = TDengine;
        for _ in 0..3 {
            assert_eq!(p.http_nodes()[0].0, "ch1");
        }
    }
    #[tokio::test]
    async fn no_replay_on_server_error() {
        let first = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let backup = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut p = ClickHouse.new_profile();
        p.import_nodes(&format!(
            "{},{}",
            first.local_addr().unwrap(),
            backup.local_addr().unwrap()
        ))
        .unwrap();
        let failing = tokio::spawn(async move {
            let (mut s, _) = first.accept().await.unwrap();
            let mut buf = [0; 4096];
            assert!(s.read(&mut buf).await.unwrap() > 0);
            s.write_all(b"HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
        });
        let client = http_client(&p).unwrap();
        let err = tokio::time::timeout(
            Duration::from_secs(2),
            http_read(&client, &p, "SELECT 1", false),
        )
        .await
        .unwrap()
        .err()
        .unwrap();
        assert!(err.to_string().contains("503"));
        failing.await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(50), backup.accept())
                .await
                .is_err()
        );
    }
}
