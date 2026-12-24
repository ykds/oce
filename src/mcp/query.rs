use crate::{
    config::{Engine::*, Profile},
    db,
};
use anyhow::{Result, bail, ensure};
use futures_util::TryStreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Query {
    pub table: String,
    pub schema: String,
    fields: Vec<String>,
    filter: Option<Value>,
    sort: String,
    descending: bool,
    limit: Option<u32>,
    offset: u32,
    count: bool,
    pipeline: Option<Vec<Value>>,
}
pub(super) fn valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 256
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
}
pub(super) fn literal(v: &Value) -> Result<String> {
    match v {
        Value::String(x) if !x.contains(['\'', '\\']) && !x.chars().any(char::is_control) => {
            Ok(format!("'{x}'"))
        }
        Value::Number(n) => Ok(n.to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        _ => bail!("SQL 条件值仅支持数字、布尔和不含单引号、反斜杠或控制字符的文本"),
    }
}
impl Query {
    pub(crate) fn validate(&self, p: &Profile) -> Result<()> {
        ensure!(
            (1..=200).contains(&self.limit()) && self.offset <= 1000000,
            "limit 应为 1 到 200，offset 最多 1000000"
        );
        ensure!(
            !self.count || (self.sort.is_empty() && self.offset == 0 && self.fields.is_empty()),
            "count 不能与排序、偏移或字段列表组合"
        );
        ensure!(
            !self.descending || !self.sort.is_empty(),
            "descending 需要 sort"
        );
        let mongo = p.engine == MongoDB;
        let field = |s: &str| {
            if mongo {
                s.split('.').all(valid)
            } else {
                valid(s)
            }
        };
        ensure!(
            self.fields.iter().all(|s| field(s)) && (self.sort.is_empty() || field(&self.sort)),
            "无效字段名"
        );
        Ok(())
    }
    fn limit(&self) -> u32 {
        self.limit.unwrap_or(30)
    }
    pub(crate) fn desktop_sql(&self, p: &Profile) -> Result<String> {
        self.statement(p, 0)
    }
    fn sql(&self, p: &Profile) -> Result<String> {
        self.statement(p, 1)
    }
    fn statement(&self, p: &Profile, extra: u32) -> Result<String> {
        ensure!(self.pipeline.is_none(), "pipeline 仅限 MongoDB");
        let ident = |s: &str| -> Result<String> {
            ensure!(valid(s), "无效标识符");
            Ok(if p.engine == Postgres {
                format!("\"{s}\"")
            } else {
                format!("`{s}`")
            })
        };
        let table = ident(&self.table)?;
        let target = if p.engine == Postgres {
            format!("{}.{table}", ident(&self.schema)?)
        } else {
            table
        };
        let fields = if self.count {
            "COUNT(*)".into()
        } else if self.fields.is_empty() {
            "*".into()
        } else {
            self.fields
                .iter()
                .map(|s| ident(s))
                .collect::<Result<Vec<_>>>()?
                .join(", ")
        };
        let mut sql = format!("SELECT {fields} FROM {target}");
        if let Some(v) = &self.filter {
            let mut conditions = Vec::new();
            for (key, val) in v
                .as_object()
                .ok_or_else(|| anyhow::anyhow!("filter 应为对象"))?
            {
                let name = ident(key)?;
                if let Some(ops) = val.as_object() {
                    ensure!(!ops.is_empty(), "空比较条件");
                    for (op, v) in ops {
                        let cmp = match op.as_str() {
                            "$eq" => "=",
                            "$ne" => "<>",
                            "$lt" => "<",
                            "$lte" => "<=",
                            "$gt" => ">",
                            "$gte" => ">=",
                            _ => bail!("不支持的比较符"),
                        };
                        conditions.push(format!("{name} {cmp} {}", literal(v)?));
                    }
                } else if val.is_null() {
                    conditions.push(format!("{name} IS NULL"))
                } else {
                    conditions.push(format!("{name} = {}", literal(val)?))
                }
            }
            if !conditions.is_empty() {
                sql.push_str(&format!(" WHERE {}", conditions.join(" AND ")))
            }
        }
        if !self.sort.is_empty() {
            sql.push_str(&format!(
                " ORDER BY {} {}",
                ident(&self.sort)?,
                if self.descending { "DESC" } else { "ASC" }
            ))
        }
        sql.push_str(&format!(" LIMIT {}", self.limit() + extra));
        if self.offset > 0 {
            sql.push_str(&format!(" OFFSET {}", self.offset))
        }
        Ok(sql)
    }
    pub(crate) fn stages(&self) -> Result<Vec<mongodb::bson::Document>> {
        self.pipeline_stages(0)
    }
    fn pipeline_stages(&self, extra: i64) -> Result<Vec<mongodb::bson::Document>> {
        use mongodb::bson::{Document, doc};
        fn check(v: &Value) -> Result<()> {
            match v {
                Value::Array(a) => {
                    for x in a {
                        check(x)?
                    }
                }
                Value::Object(o) => {
                    for (k, x) in o {
                        ensure!(
                            !k.contains('\0')
                                && !matches!(
                                    k.as_str(),
                                    "$where"
                                        | "$function"
                                        | "$accumulator"
                                        | "$out"
                                        | "$merge"
                                        | "$lookup"
                                        | "$unionWith"
                                        | "$graphLookup"
                                        | "$code"
                                ),
                            "禁止写入、脚本或跨集合操作"
                        );
                        check(x)?
                    }
                }
                _ => (),
            }
            Ok(())
        }
        let mut stages = Vec::new();
        if let Some(f) = &self.filter {
            ensure!(f.is_object(), "filter 应为对象");
            stages.push(json!({"$match":f}))
        }
        for stage in self.pipeline.iter().flatten() {
            ensure!(
                stage.as_object().is_some_and(|o| o.len() == 1
                    && matches!(
                        o.keys().next().unwrap().as_str(),
                        "$match"
                            | "$group"
                            | "$project"
                            | "$sort"
                            | "$limit"
                            | "$skip"
                            | "$count"
                            | "$unwind"
                            | "$addFields"
                            | "$set"
                            | "$unset"
                            | "$sample"
                    )),
                "不支持的聚合阶段"
            );
            stages.push(stage.clone());
        }
        let mut result = Vec::new();
        for stage in stages {
            check(&stage)?;
            result.push(
                Document::try_from(stage.as_object().unwrap().clone())
                    .map_err(|_| anyhow::anyhow!("无效的 BSON 条件"))?,
            );
        }
        if self.count {
            result.push(doc! {"$count":"count"});
            return Ok(result);
        }
        if !self.sort.is_empty() {
            result.push(doc! {"$sort":{&self.sort:if self.descending{-1}else{1}}})
        }
        if self.offset > 0 {
            result.push(doc! {"$skip":self.offset as i64})
        }
        result.push(doc! {"$limit":self.limit() as i64+extra});
        if !self.fields.is_empty() {
            let mut fields = doc! {"_id":0};
            for field in &self.fields {
                fields.insert(field, 1);
            }
            result.push(doc! {"$project":fields})
        }
        Ok(result)
    }
}
pub(super) enum Client {
    Mongo(mongodb::Client),
    Http(reqwest::Client),
    Ws(taos::Taos),
    Pg(tokio_postgres::Client, db::Guard),
}
impl Client {
    pub(super) async fn get<'a>(p: &Profile, slot: &'a mut Option<Client>) -> Result<&'a Client> {
        if slot.is_none() {
            *slot = Some(Self::connect(p).await?)
        }
        Ok(slot.as_ref().unwrap())
    }
    pub(super) async fn execute_sql(&self, p: &Profile, sql: &str) -> Result<db::Grid> {
        match self {
            Self::Pg(c, _guard) => db::pg_read(c, sql, false).await,
            Self::Ws(c) => db::ws_read(c, sql, false).await,
            Self::Http(c) => db::http_read(c, p, sql, false).await,
            Self::Mongo(_) => bail!("MongoDB 不支持 SQL"),
        }
    }

    async fn connect(p: &Profile) -> Result<Self> {
        Ok(match p.engine {
            MongoDB => Self::Mongo(db::mongo_client(p)?),
            TDengine if p.ws => Self::Ws(db::ws_connect(p).await?),
            Postgres => {
                let (c, g) = db::pg_connect(p, true).await?;
                Self::Pg(c, g)
            }
            _ => Self::Http(db::http_client(p)?),
        })
    }
}
pub(super) async fn execute(p: &Profile, q: Query, cache: &mut Option<Client>) -> Result<Value> {
    q.validate(p)?;
    let mongo = p.engine == MongoDB;
    let stages = if mongo { q.pipeline_stages(1)? } else { vec![] };
    let sql = if mongo { String::new() } else { q.sql(p)? };
    let limit = q.limit() as usize;
    let read = async {
        let mut g = match Client::get(p, cache).await? {
            Client::Mongo(c) => {
                use mongodb::bson::{Bson, Document};
                let mut rows = Vec::new();
                let mut cur = c
                    .database(&p.db)
                    .collection::<Document>(&q.table)
                    .aggregate(stages)
                    .max_time(Duration::from_secs(10))
                    .batch_size((limit + 1) as u32)
                    .await?;
                let mut bytes = 0;
                while let Some(d) = cur.try_next().await? {
                    if rows.len() == limit {
                        return Ok(json!({"documents":rows,"more":true}));
                    }
                    let v = Bson::Document(d).into_relaxed_extjson();
                    bytes += v.to_string().len();
                    ensure!(bytes <= super::MAX_OUTPUT, "size");
                    rows.push(v);
                }
                if q.count && rows.is_empty() {
                    rows.push(json!({"count":0}))
                }
                return Ok(json!({"documents":rows,"more":false}));
            }
            client => client.execute_sql(p, &sql).await?,
        };
        let more = g.limited || g.rows.len() > limit;
        g.rows.truncate(limit);
        Ok::<_, anyhow::Error>(json!({"columns":g.cols,"rows":g.rows,"more":more}))
    };
    read.await.map_err(|_| {
        *cache = None;
        anyhow::anyhow!("查询失败，请检查连接、字段、权限或缩小结果范围")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_select() {
        let p = TDengine.new_profile();
        let mut q = Query {
            table: "meters".into(),
            filter: Some(json!({"ts":{"$gte":123}})),
            sort: "ts".into(),
            descending: true,
            ..Default::default()
        };
        assert_eq!(
            q.sql(&p).unwrap(),
            "SELECT * FROM `meters` WHERE `ts` >= 123 ORDER BY `ts` DESC LIMIT 31"
        );
        q.filter = Some(json!({"a":"' OR 1=1"}));
        assert!(q.sql(&p).is_err());
        q.filter = None;
        q.table = "a`;DROP TABLE x".into();
        assert!(q.sql(&p).is_err());
    }
    #[test]
    fn no_code_or_side_effects() {
        for v in [
            json!({"$out":"x"}),
            json!({"$merge":"t"}),
            json!({"$project":{"x":{"$function":{}}}}),
            json!({"$match":{"$where":"x"}}),
            json!({"$lookup":{}}),
        ] {
            assert!(
                Query {
                    pipeline: Some(vec![v]),
                    ..Default::default()
                }
                .stages()
                .is_err()
            );
        }
    }
}

#[cfg(test)]
#[path = "mongo_wire.rs"]
mod mongo_wire;
