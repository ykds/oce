use super::*;
use anyhow::{Result, bail, ensure};
use mongodb::bson::{Bson, Document, doc};
use serde_json::{Value, json};

pub fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "Null",
        Value::String(_) => "String",
        Value::Bool(_) => "Boolean",
        Value::Array(_) => "Array",
        Value::Number(_) => "Number",
        Value::Object(m) if m.len() == 1 => match m.keys().next().unwrap().as_str() {
            "$numberInt" => "Int32",
            "$numberLong" => "Int64",
            "$numberDouble" => "Double",
            "$numberDecimal" => "Decimal128",
            "$date" => "Date",
            "$oid" => "ObjectId",
            "$binary" => "Binary",
            "$timestamp" => "Timestamp",
            "$regularExpression" => "Regex",
            "$maxKey" => "MaxKey",
            "$minKey" => "MinKey",
            _ => "Object",
        },
        _ => "Object",
    }
}
pub fn input(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.into();
    }
    for k in [
        "$numberInt",
        "$numberLong",
        "$numberDouble",
        "$numberDecimal",
        "$oid",
    ] {
        if let Some(s) = v[k].as_str() {
            return s.into();
        }
    }
    if let Some(ms) = v["$date"]["$numberLong"].as_str() {
        return ms.into();
    }
    v.to_string()
}
pub fn convert(v: &Value, text: &str) -> Result<Value> {
    let value = match kind(v) {
        "String" => json!(text),
        "Boolean" => json!(text.parse::<bool>().context("请输入 true 或 false")?),
        "Int32" => json!({"$numberInt":text.parse::<i32>()?.to_string()}),
        "Int64" => json!({"$numberLong":text.parse::<i64>()?.to_string()}),
        "Double" => {
            text.parse::<f64>()?;
            json!({"$numberDouble":text})
        }
        "Decimal128" => json!({"$numberDecimal":text}),
        "Date" => {
            if let Ok(ms) = text.parse::<i64>() {
                json!({"$date":{"$numberLong":ms.to_string()}})
            } else {
                json!({"$date":text})
            }
        }
        "ObjectId" => json!({"$oid":text}),
        _ => serde_json::from_str(text).context("请填写有效的 JSON 值")?,
    };
    let bson = Bson::try_from(value)?;
    Ok(bson.into_canonical_extjson())
}
pub fn original(row: &Row) -> Result<Value> {
    Ok(serde_json::from_str(
        row.first().and_then(Option::as_deref).context("文档为空")?,
    )?)
}
pub fn editable(path: &str) -> Result<()> {
    ensure!(
        !path.is_empty() && path != "/_id" && !path.starts_with("/_id/"),
        "_id 是记录标识，不能修改"
    );
    Ok(())
}
pub async fn apply(p: &Profile, batch: &write::Batch, done: &mut usize) -> Result<()> {
    let collection = db::mongo_client(p)?
        .database(&p.db)
        .collection::<Document>(&batch.target.table);
    for (i, old, new) in &batch.changes {
        let decode = |row: &Row| -> Result<Document> {
            let v = original(row)?;
            let b = Bson::try_from(v.clone())?;
            ensure!(
                b.clone().into_canonical_extjson() == v,
                "文档含无法无损还原的 BSON 类型"
            );
            match b {
                Bson::Document(d) => Ok(d),
                _ => bail!("需要文档"),
            }
        };
        let before = decode(old)?;
        let id = before.get("_id").context("缺少 _id")?;
        let filter =
            doc! {"_id":{"$eq":id.clone()},"$expr":{"$eq":["$$ROOT",{"$literal":before.clone()}]}};
        let collation = mongodb::options::Collation::builder()
            .locale("simple".to_string())
            .build();
        let Some(new) = new else {
            let result = collection.delete_one(filter).collation(collation).await?;
            ensure!(
                result.deleted_count == 1,
                "第 {} 条文档已变化或不存在，请刷新",
                i + 1
            );
            *done += 1;
            continue;
        };
        let after = decode(new)?;
        ensure!(Some(id) == after.get("_id"), "不能修改 _id");
        let mut set = Document::new();
        let mut unset = Document::new();
        for key in before.keys().chain(after.keys()) {
            if before.get(key) == after.get(key) {
                continue;
            }
            ensure!(
                !key.contains('.') && !key.starts_with('$') && !key.is_empty(),
                "不支持该字段名称"
            );
            if let Some(v) = after.get(key) {
                set.insert(key, v.clone());
            } else {
                unset.insert(key, "");
            }
        }
        let mut update = Document::new();
        if !set.is_empty() {
            update.insert("$set", set);
        }
        if !unset.is_empty() {
            update.insert("$unset", unset);
        }
        ensure!(!update.is_empty(), "没有有效修改");
        let result = collection
            .update_one(filter, update)
            .collation(collation)
            .await?;
        ensure!(
            result.matched_count == 1,
            "第 {} 条文档已变化或不存在，请刷新",
            i + 1
        );
        *done += 1;
    }
    Ok(())
}
