//! A single database-scoped MongoDB command. Never accept shell text or driver envelopes.
use super::*;
use futures_util::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};

#[cfg(test)]
mod tests;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    command: serde_json::Map<String, Value>,
}

#[derive(Clone, Copy, PartialEq)]
enum Access {
    Read,
    Write,
    Ddl,
    ReadWrite,
    ReplaceCollection,
}

impl Access {
    fn check(self, p: Permissions) -> Result<()> {
        use Access::*;
        if matches!(self, Read | ReadWrite | ReplaceCollection) {
            ensure!(p.mongo_query, "MongoDB 原生「查询数据」未授权");
        }
        if matches!(self, Write | ReadWrite | ReplaceCollection) {
            ensure!(p.mongo_write, "MongoDB 原生「修改数据」未授权");
        }
        if matches!(self, Ddl | ReplaceCollection) {
            ensure!(p.mongo_ddl, "MongoDB 原生「修改结构」未授权");
        }
        Ok(())
    }
}

// Positive command and option lists keep transaction, routing and write concern fields
// under driver control. Command names are not inferred from the client's JSON key order.
fn spec(name: &str) -> Option<(Access, &'static str)> {
    use Access::*;
    Some(match name {
        "find" => (
            Read,
            "filter sort projection hint skip limit batchSize singleBatch max min returnKey showRecordId collation let allowDiskUse",
        ),
        "aggregate" => (Read, "pipeline cursor allowDiskUse collation hint let"),
        "count" => (Read, "query limit skip hint collation"),
        "distinct" => (Read, "key query collation hint"),
        "explain" => (Read, "verbosity"),
        "listCollections" => (Read, "filter cursor nameOnly authorizedCollections"),
        "listIndexes" => (Read, "cursor"),
        "dbStats" => (Read, "scale freeStorage"),
        "collStats" => (Read, "scale indexDetails indexDetailsKey indexDetailsName"),
        "insert" => (Write, "documents ordered"),
        "update" => (Write, "updates ordered let"),
        "delete" => (Write, "deletes ordered let"),
        "findAndModify" => (
            ReadWrite,
            "query sort remove update new fields upsert arrayFilters collation hint let",
        ),
        "create" => (
            Ddl,
            "capped size max validator validationLevel validationAction collation timeseries expireAfterSeconds clusteredIndex changeStreamPreAndPostImages",
        ),
        "drop" => (Ddl, ""),
        "collMod" => (
            Ddl,
            "index validator validationLevel validationAction expireAfterSeconds changeStreamPreAndPostImages timeseries",
        ),
        "createIndexes" => (Ddl, "indexes"),
        "dropIndexes" => (Ddl, "index"),
        _ => return None,
    })
}

fn collection(v: &Bson) -> Result<&str> {
    let s = v.as_str().unwrap_or_default();
    ensure!(
        !s.is_empty() && !s.contains(['$', '\0']) && !s.starts_with("system."),
        "仅允许当前库的普通集合"
    );
    Ok(s)
}

fn check_value(value: &Bson) -> Result<()> {
    match value {
        Bson::Document(d) => {
            for (k, v) in d {
                ensure!(
                    !k.contains('\0')
                        && !matches!(
                            k.as_str(),
                            "$where" | "$function" | "$accumulator" | "$code" | "$db" | "$eval"
                        ),
                    "禁止脚本或指定数据库"
                );
                check_value(v)?;
            }
        }
        Bson::Array(a) => {
            for v in a {
                check_value(v)?;
            }
        }
        Bson::JavaScriptCode(_) | Bson::JavaScriptCodeWithScope(_) => bail!("不支持 JavaScript"),
        _ => {}
    }
    Ok(())
}

fn required<'a>(d: &'a Document, key: &str) -> Result<&'a Bson> {
    d.get(key).ok_or_else(|| anyhow::anyhow!("缺少 {key}"))
}
fn object(v: &Bson) -> Result<&Document> {
    v.as_document()
        .ok_or_else(|| anyhow::anyhow!("需要 BSON 文档"))
}

// Inspect nested pipelines too. Only the outermost final stage may write, and only
// string destinations are allowed so the database cannot be changed by a subdocument.
fn pipeline(value: &Bson, outer: bool, w: &Worker) -> Result<Access> {
    let stages = value
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("pipeline 应为数组"))?;
    for (i, stage) in stages.iter().enumerate() {
        let stage = object(stage)?;
        ensure!(stage.len() == 1, "每个聚合阶段只允许一个操作");
        let (op, arg) = stage.iter().next().unwrap();
        match op.as_str() {
            "$lookup" | "$graphLookup" | "$unionWith" => {
                if op == "$unionWith" && arg.as_str().is_some() {
                    collection(arg)?;
                    continue;
                }
                let d = object(arg)?;
                ensure!(!d.contains_key("db"), "禁止跨库聚合");
                collection(required(
                    d,
                    if op == "$unionWith" { "coll" } else { "from" },
                )?)?;
                if let Some(nested) = d.get("pipeline") {
                    pipeline(nested, false, w)?;
                }
            }
            "$facet" => {
                for branch in object(arg)?.values() {
                    pipeline(branch, false, w)?;
                }
            }
            "$out" | "$merge" if outer && i + 1 == stages.len() => {
                let dest = if op == "$merge" && arg.as_document().is_some() {
                    required(object(arg)?, "into")?
                } else {
                    arg
                };
                let name = collection(dest)?;
                w.resolve(&mut String::new(), name)?;
                return Ok(if op == "$merge" {
                    Access::ReadWrite
                } else {
                    Access::ReplaceCollection
                });
            }
            "$match" | "$group" | "$project" | "$sort" | "$limit" | "$skip" | "$count"
            | "$unwind" | "$addFields" | "$set" | "$unset" | "$sample" | "$bucket"
            | "$bucketAuto" | "$densify" | "$fill" | "$geoNear" | "$redact" | "$replaceRoot"
            | "$replaceWith" | "$setWindowFields" | "$sortByCount" | "$indexStats"
            | "$collStats" | "$documents" => {}
            _ => bail!("不支持的聚合阶段或嵌套写入"),
        }
    }
    Ok(Access::Read)
}

fn filter(d: &Document, key: &str) -> Result<()> {
    ensure!(
        !object(required(d, key)?)?.is_empty(),
        "更新和删除须有非空筛选条件"
    );
    Ok(())
}

struct Plan {
    name: String,
    cmd: Document,
    access: Access,
}
impl Plan {
    fn new(mut d: Document, w: &Worker, explain: bool) -> Result<Self> {
        use Access::*;
        // "update" is also a document-valued argument of findAndModify.
        let name = d
            .keys()
            .find(|k| {
                spec(k).is_some() && !(k.as_str() == "update" && d.contains_key("findAndModify"))
            })
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("不支持的 MongoDB 命令"))?;
        let (mut access, opts) = spec(&name).unwrap();
        let target = d.remove(&name).unwrap();
        ensure!(
            d.keys()
                .all(|k| matches!(k.as_str(), "comment" | "maxTimeMS")
                    || opts.split_ascii_whitespace().any(|s| s == k)),
            "不支持的命令参数或多条命令"
        );
        if explain {
            ensure!(
                matches!(name.as_str(), "find" | "aggregate" | "count" | "distinct"),
                "仅支持解释查询命令"
            );
        }
        let mut cmd = Document::new();
        match name.as_str() {
            "explain" => {
                let inner = Self::new(object(&target)?.clone(), w, true)?;
                cmd.insert(&name, inner.cmd);
            }
            "listCollections" | "dbStats" => {
                ensure!(
                    matches!(target, Bson::Int32(1) | Bson::Int64(1)),
                    "命令参数须为 1"
                );
                cmd.insert(&name, 1);
            }
            _ => {
                let t = collection(&target)?;
                if matches!(access, Write | ReadWrite) {
                    w.resolve(&mut String::new(), t)?;
                }
                cmd.insert(&name, target);
            }
        }
        match name.as_str() {
            "aggregate" => {
                access = pipeline(required(&d, "pipeline")?, !explain, w)?;
                if !d.contains_key("cursor") {
                    d.insert("cursor", doc! {});
                }
            }
            "findAndModify" => {
                filter(&d, "query")?;
                if let Some(update) = d.get("update") {
                    ensure!(
                        update.as_document().is_some() || update.as_array().is_some(),
                        "update 须为文档或管道"
                    );
                }
            }
            "insert" | "update" | "delete" | "createIndexes" => {
                let (key, q) = match name.as_str() {
                    "insert" => ("documents", false),
                    "createIndexes" => ("indexes", false),
                    "update" => ("updates", true),
                    _ => ("deletes", true),
                };
                let batch = required(&d, key)?
                    .as_array()
                    .ok_or_else(|| anyhow::anyhow!("需要数组"))?;
                ensure!((1..=100).contains(&batch.len()), "每批 1 到 100 项");
                for item in batch {
                    let item = object(item)?;
                    if q {
                        filter(item, "q")?;
                    }
                }
            }
            _ => {}
        }
        if let Some(cursor) = d.get("cursor") {
            ensure!(
                object(cursor)?.keys().all(|k| k == "batchSize"),
                "cursor 仅允许 batchSize"
            );
        }
        if let Some(time) = d.get("maxTimeMS") {
            ensure!(
                time.as_i64()
                    .or_else(|| time.as_i32().map(i64::from))
                    .is_some_and(|n| (1..=10000).contains(&n)),
                "maxTimeMS 须为 1 至 10000"
            );
        } else if !explain {
            d.insert("maxTimeMS", 10000);
        }
        cmd.extend(d);
        Ok(Self { name, cmd, access })
    }
}

impl Worker {
    pub(super) async fn native_mongo(&mut self, args: Value) -> Result<Value> {
        ensure!(
            self.p.engine == MongoDB && !self.p.db.is_empty(),
            "请选择共享的 MongoDB 库"
        );
        let Request { command } = serde_json::from_value(args)
            .map_err(|_| anyhow::anyhow!("仅接受 connection 和 command 对象"))?;
        let d = Document::try_from(command).map_err(|_| anyhow::anyhow!("无效的 Extended JSON"))?;
        for v in d.values() {
            check_value(v)?;
        }
        let Plan { name, cmd, access } = Plan::new(d, self, false)?;
        access.check(self.policy.current())?;
        let query::Client::Mongo(client) = query::Client::get(&self.p, &mut self.driver)
            .await
            .map_err(|_| anyhow::anyhow!("无法连接 MongoDB"))?
        else {
            bail!("需要 MongoDB 连接")
        };
        let database = client.database(&self.p.db);
        access.check(self.policy.current())?;
        if access != Access::Read {
            self.fields = Default::default();
        }
        let change = match name.as_str() {
            "create" | "drop" | "createIndexes" => {
                Some((String::new(), cmd.get_str(&name)?.to_owned()))
            }
            _ => None,
        };
        let result = run(database, &name, cmd).await.map_err(|_| {
            anyhow::anyhow!(if access == Access::Read {
                "MongoDB 查询失败，请核对命令、权限和结果大小"
            } else {
                "MongoDB 写入未确认，可能部分成功，请核实后再重试"
            })
        })?;
        if let Some(t) = change {
            if name == "drop" {
                self.objects.retain(|v| v != &t);
            } else if !self.objects.contains(&t) {
                self.objects.push(t);
            }
        }
        Ok(result)
    }
}

async fn run(db: mongodb::Database, name: &str, cmd: Document) -> Result<Value> {
    if matches!(
        name,
        "find" | "aggregate" | "listCollections" | "listIndexes"
    ) {
        let mut cursor = db.run_cursor_command(cmd).await?;
        let mut documents = Vec::new();
        let mut bytes = 0;
        while let Some(d) = cursor.try_next().await? {
            if documents.len() == 200 {
                return Ok(json!({"documents":documents,"more":true}));
            }
            let v = Bson::Document(d).into_relaxed_extjson();
            bytes += serde_json::to_vec(&v)?.len();
            ensure!(bytes <= MAX_OUTPUT, "结果过大");
            documents.push(v);
        }
        Ok(json!({"documents":documents,"more":false}))
    } else {
        let mut d = db.run_command(cmd).await?;
        ensure!(
            !d.contains_key("writeConcernError") && !d.contains_key("writeErrors"),
            "写入失败"
        );
        d.remove("$clusterTime");
        d.remove("operationTime");
        Ok(Bson::Document(d).into_relaxed_extjson())
    }
}
