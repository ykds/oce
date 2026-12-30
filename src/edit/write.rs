use super::*;
use crate::sql::quote;
use anyhow::{Result, bail, ensure};
use tokio_postgres::SimpleQueryMessage;

#[derive(Clone, Default)]
pub struct Target {
    pub table: String,
    pub keys: Vec<usize>,
    pub locked: Vec<usize>,
    pub types: Vec<String>,
    pub oid: u32,
}

pub async fn pg_target(client: &tokio_postgres::Client, q: &str, g: &Grid) -> Result<Target> {
    let stmt = client.prepare(q).await?;
    let columns = stmt.columns();
    let oid = columns
        .first()
        .and_then(|c| c.table_oid())
        .context("缺少来源表")?;
    ensure!(
        columns.len() == g.cols.len() && columns.iter().all(|c| c.table_oid() == Some(oid)),
        "结果含表达式或多个来源表"
    );
    let meta=client.query("SELECT n.nspname,c.relname,a.attnum,a.attname,coalesce(a.attnum=ANY(i.indkey[0:i.indnkeyatts-1]),false),a.attgenerated<>'' OR a.attidentity<>'' FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON c.relnamespace=n.oid JOIN pg_catalog.pg_attribute a ON a.attrelid=c.oid LEFT JOIN pg_catalog.pg_index i ON c.oid=i.indrelid AND i.indisprimary AND i.indisvalid WHERE c.oid=$1 AND c.relkind IN ('r','p') AND a.attnum>0 AND NOT a.attisdropped",&[&oid]).await?;
    let first = meta.first().context("仅支持普通表")?;
    let mut target = Target {
        oid,
        table: format!("{}.{}", quote(first.get(0)), quote(first.get(1))),
        ..Default::default()
    };
    for (j, c) in columns.iter().enumerate() {
        let m = meta
            .iter()
            .find(|r| Some(r.get::<_, i16>(2)) == c.column_id())
            .context("列来源不明")?;
        ensure!(
            m.get::<_, &str>(3) == g.cols[j] && !g.cols[..j].contains(&g.cols[j]),
            "不支持别名或重复列"
        );
        if m.get(4) {
            target.keys.push(j);
        }
        if m.get(5) {
            target.locked.push(j);
        }
    }
    ensure!(
        !target.keys.is_empty() && target.keys.len() == meta.iter().filter(|m| m.get(4)).count(),
        "需要完整主键"
    );
    Ok(target)
}

pub fn ch_table(q: &str) -> Option<String> {
    let mut words = q.trim().trim_end_matches(';').split_whitespace();
    if !words.next()?.eq_ignore_ascii_case("select")
        || words.next()? != "*"
        || !words.next()?.eq_ignore_ascii_case("from")
    {
        return None;
    }
    let name = words.next()?;
    let name = name
        .strip_prefix('`')
        .and_then(|s| s.strip_suffix('`'))
        .unwrap_or(name);
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let rest = words.collect::<Vec<_>>().join(" ").to_lowercase();
    if !rest.is_empty()
        && !["limit ", "where ", "order by ", "offset "]
            .iter()
            .any(|s| rest.starts_with(s))
    {
        return None;
    }
    if rest.contains([';', '/', '#'])
        || rest.contains("--")
        || rest.split(|c: char| !c.is_alphanumeric()).any(|s| {
            matches!(
                s,
                "select"
                    | "join"
                    | "union"
                    | "except"
                    | "intersect"
                    | "format"
                    | "settings"
                    | "into"
            )
        })
    {
        return None;
    }
    Some(name.to_owned())
}
fn hex(s: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for b in s.bytes() {
        write!(&mut out, "{b:02x}").unwrap();
    }
    format!("unhex('{out}')")
}
pub async fn ch_target(
    client: &reqwest::Client,
    p: &Profile,
    table: String,
    g: &Grid,
) -> Result<Target> {
    let meta=db::http_read(client,p,&format!("SELECT name,type,is_in_primary_key,is_in_sorting_key,is_in_partition_key,default_kind FROM system.columns WHERE database=currentDatabase() AND table={} AND table IN (SELECT name FROM system.tables WHERE database=currentDatabase() AND engine IN ('MergeTree','ReplicatedMergeTree')) ORDER BY position",hex(&table)),false).await?;
    ensure!(
        meta.rows.len() == g.cols.len(),
        "仅支持直接读取 MergeTree 表"
    );
    let mut t = Target {
        table,
        ..Default::default()
    };
    for (j, r) in meta.rows.iter().enumerate() {
        ensure!(
            r.len() == 6 && r[0].as_ref() == Some(&g.cols[j]),
            "列不匹配"
        );
        if r[2].as_deref() == Some("1") {
            t.keys.push(j)
        }
        let ty = r[1].as_deref().context("缺少列类型")?;
        if r[3].as_deref() == Some("1")
            || r[4].as_deref() == Some("1")
            || matches!(r[5].as_deref(), Some("MATERIALIZED" | "ALIAS"))
            || !scalar(ty)
        {
            t.locked.push(j)
        }
        t.types.push(ty.to_owned());
    }
    ensure!(
        !t.keys.is_empty() && t.keys.iter().all(|&j| scalar(&t.types[j])),
        "没有可用主键"
    );
    Ok(t)
}
fn scalar(ty: &str) -> bool {
    let simple = ty
        .trim_start_matches("Nullable(")
        .trim_start_matches("LowCardinality(");
    [
        "Int", "UInt", "Float", "Decimal", "Date", "String", "Bool", "UUID", "IPv4", "IPv6",
    ]
    .iter()
    .any(|t| simple.starts_with(t))
}
fn pg_value(s: &Option<String>) -> String {
    match s {
        None => "NULL".into(),
        Some(s) => format!("E'{}'", s.replace('\\', "\\\\").replace('\'', "''")),
    }
}
fn ch_value(s: &Option<String>, ty: &str) -> String {
    match s {
        None => "NULL".into(),
        Some(s) => format!("accurateCast({}, {})", hex(s), hex(ty)),
    }
}
impl Target {
    pub fn supports_delete(&self, width: usize) -> bool {
        self.types.len() == width && self.types.iter().all(|ty| scalar(ty))
    }
}
pub struct Batch {
    pub target: Target,
    pub cols: Vec<String>,
    pub changes: Vec<(usize, Row, Option<Row>)>,
}
impl Batch {
    fn parts(&self, old: &Row, new: Option<&Row>, ch: bool) -> Result<(String, Option<String>)> {
        let t = &self.target;
        ensure!(
            !t.keys.is_empty()
                && old.len() == self.cols.len()
                && new.is_none_or(|r| old.len() == r.len()),
            "缺少主键或原始列"
        );
        if ch && new.is_none() {
            ensure!(t.supports_delete(old.len()), "含无法核对原值的列");
        }
        let name = |j: usize| {
            if ch {
                format!(
                    "`{}`",
                    self.cols[j].replace('\\', "\\\\").replace('`', "``")
                )
            } else {
                quote(&self.cols[j])
            }
        };
        let val = |j: usize, v: &Option<String>| {
            if ch {
                ch_value(v, &t.types[j])
            } else {
                pg_value(v)
            }
        };
        let mut filter = vec![];
        let mut set = vec![];
        for &j in &t.keys {
            ensure!(matches!(old.get(j), Some(Some(_))), "主键为空");
            filter.push(format!("{}={}", name(j), val(j, &old[j])));
        }
        for j in 0..old.len() {
            if new.is_none_or(|r| old[j] != r[j]) {
                if let Some(row) = new {
                    ensure!(
                        !t.keys.contains(&j) && !t.locked.contains(&j),
                        "受保护列不可写"
                    );
                    set.push(format!("{}={}", name(j), val(j, &row[j])));
                } else if t.keys.contains(&j) {
                    continue;
                }
                if ch {
                    filter.push(match &old[j] {
                        None => format!("isNull({})", name(j)),
                        Some(_) => format!("{}={}", name(j), val(j, &old[j])),
                    });
                }
            }
        }
        ensure!(new.is_none() || !set.is_empty(), "没有修改");
        Ok((filter.join(" AND "), new.map(|_| set.join(", "))))
    }

    async fn postgres(&self, p: &Profile) -> Result<()> {
        let (mut client, _guard) = db::pg_connect(p, false).await?;
        let tx = client.transaction().await?;
        tx.batch_execute("SET LOCAL lock_timeout='5s'; SET LOCAL standard_conforming_strings=on")
            .await?;
        let table = &self.target.table;
        let fields = self
            .cols
            .iter()
            .map(|s| quote(s))
            .collect::<Vec<_>>()
            .join(",");
        let stmt = tx.prepare(&format!("SELECT {fields} FROM {table}")).await?;
        ensure!(
            stmt.columns()
                .iter()
                .all(|c| c.table_oid() == Some(self.target.oid)),
            "表已变化，请刷新"
        );
        for (index, old, new) in &self.changes {
            let (filter, set) = self.parts(old, new.as_ref(), false)?;
            let rows = tx
                .simple_query(&format!(
                    "SELECT {fields} FROM {table} WHERE {filter} FOR UPDATE"
                ))
                .await?;
            let mut rows = rows.iter().filter_map(|r| {
                if let SimpleQueryMessage::Row(row) = r {
                    Some(row)
                } else {
                    None
                }
            });
            ensure!(
                rows.next().is_some_and(|r| old
                    .iter()
                    .enumerate()
                    .all(|(j, v)| r.get(j) == v.as_deref()))
                    && rows.next().is_none(),
                "第 {} 行已变化或不存在，请刷新",
                index + 1
            );
            let query = match set {
                Some(set) => format!("UPDATE {table} SET {set} WHERE {filter}"),
                None => format!("DELETE FROM {table} WHERE {filter}"),
            };
            let n = tx.execute(&query, &[]).await?;
            ensure!(n == 1, "第 {} 行写入数量异常", index + 1);
        }
        tx.commit().await?;
        Ok(())
    }
    async fn clickhouse(&self, p: &Profile, done: &mut usize) -> Result<()> {
        let client = db::http_client(p)?;
        let table = format!("`{}`", self.target.table);
        for (i, old, new) in &self.changes {
            let (filter, set) = self.parts(old, new.as_ref(), true)?;
            let read = format!(
                "SELECT * FROM {table} WHERE {} LIMIT 2",
                self.target
                    .keys
                    .iter()
                    .map(|&j| format!(
                        "`{}`={}",
                        self.cols[j].replace('\\', "\\\\").replace('`', "``"),
                        ch_value(&old[j], &self.target.types[j])
                    ))
                    .collect::<Vec<_>>()
                    .join(" AND ")
            );
            let found = db::http_read(&client, p, &read, false).await?;
            ensure!(
                !found.limited
                    && found.cols == self.cols
                    && found.rows.len() == 1
                    && found.rows[0] == *old,
                "第 {} 行已变化或主键不唯一，请刷新",
                i + 1
            );
            let operation = match set {
                Some(set) => format!("UPDATE {set}"),
                None => "DELETE".into(),
            };
            db::http_read(
                &client,
                p,
                &format!(
                    "ALTER TABLE {table} {operation} WHERE {filter} SETTINGS mutations_sync=1"
                ),
                false,
            )
            .await?;
            let verify = if let Some(row) = new {
                let (expected, _) = self.parts(row, Some(old), true)?;
                format!("SELECT * FROM {table} WHERE {expected} LIMIT 2")
            } else {
                read
            };
            let check = db::http_read(&client, p, &verify, false).await?;
            ensure!(
                check.cols == self.cols
                    && check.rows.len() == usize::from(new.is_some())
                    && !check.limited,
                "第 {} 行未能验证，请刷新确认",
                i + 1
            );
            *done += 1;
        }
        Ok(())
    }
    pub async fn apply(&self, p: &Profile, done: &mut usize) -> Result<()> {
        match p.engine {
            Postgres => self.postgres(p).await?,
            ClickHouse => self.clickhouse(p, done).await?,
            MongoDB => mongo::apply(p, self, done).await?,
            TDengine => bail!("此 TDengine 连接不支持行内更新"),
        }
        *done = self.changes.len();
        Ok(())
    }
}

#[test]
fn delete_predicate_requires_keys_and_matches_clickhouse_values() {
    let mut batch = Batch {
        target: Target {
            keys: vec![0],
            types: vec!["UInt32".into(), "Nullable(String)".into()],
            ..Default::default()
        },
        cols: vec!["id".into(), "note".into()],
        changes: vec![],
    };
    let row = vec![Some("42".into()), None];
    let (filter, set) = batch.parts(&row, None, true).unwrap();
    assert!(filter.starts_with("`id`=accurateCast(") && filter.ends_with(" AND isNull(`note`)"));
    assert!(set.is_none());
    batch.target.types[1] = "Array(String)".into();
    assert!(batch.parts(&row, None, true).is_err());
    batch.target.keys.push(1);
    assert!(batch.parts(&row, None, false).is_err());
    batch.target.keys.clear();
    assert!(batch.parts(&row, None, false).is_err());
}
