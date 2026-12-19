use super::{query::Client, *};
use crate::db;
use futures_util::TryStreamExt;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

const TTL: Duration = Duration::from_secs(300);
const CAPACITY: usize = 32;

#[derive(Default)]
pub(super) struct Cache(HashMap<(String, String), (Instant, Value)>);

impl Cache {
    pub async fn describe(
        &mut self,
        p: &Profile,
        schema: String,
        table: String,
        refresh: bool,
        driver: &mut Option<Client>,
    ) -> Result<Value> {
        let key = (schema, table);
        if !refresh
            && let Some((at, fields)) = self.0.get(&key)
            && at.elapsed() < TTL
        {
            let mut hit = fields.clone();
            hit["cached"] = json!(true);
            return Ok(hit);
        }
        self.0.remove(&key);
        let data = load(p, &key.0, &key.1, driver).await?;
        // Keep only bounded metadata, never sample documents or query results.
        if serde_json::to_vec(&data)?.len() <= 65536 {
            if self.0.len() >= CAPACITY
                && let Some(oldest) = self
                    .0
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(k, _)| k.clone())
            {
                self.0.remove(&oldest);
            }
            self.0.insert(key, (Instant::now(), data.clone()));
        }
        Ok(data)
    }
}
fn describe_sql(p: &Profile, schema: &str, table: &str) -> Result<String> {
    ensure!(query::valid(table), "不支持此表名");
    if p.engine == Postgres {
        ensure!(query::valid(schema), "不支持此 schema 名称");
        return Ok(format!("SELECT a.attname AS name, pg_catalog.format_type(a.atttypid,a.atttypmod) AS type, pg_catalog.col_description(c.oid,a.attnum) AS comment
            FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_class c ON c.oid=a.attrelid
            JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
            WHERE n.nspname='{schema}' AND c.relname='{table}' AND a.attnum>0 AND NOT a.attisdropped ORDER BY a.attnum"));
    }
    Ok(db::describe(p, schema, table))
}
async fn load(
    p: &Profile,
    schema: &str,
    table: &str,
    driver: &mut Option<Client>,
) -> Result<Value> {
    let sql = if p.engine == MongoDB {
        None
    } else {
        Some(describe_sql(p, schema, table)?)
    };
    let read = async {
        let client = Client::get(p, driver).await?;
        if let Client::Mongo(c) = client {
            use mongodb::bson::{Document, doc};
            // Project only type names on the server, with a bounded sample.
            let stages = vec![
                doc! {"$limit":8},
                doc! {"$project":{"_id":0,"fields":{"$map":{
                    "input":{"$objectToArray":"$$ROOT"},"as":"field",
                    "in":{"name":"$$field.k","type":{"$type":"$$field.v"}}
                }}}},
            ];
            let mut cur = c
                .database(&p.db)
                .collection::<Document>(table)
                .aggregate(stages)
                .max_time(Duration::from_secs(8))
                .await?;
            let mut types = BTreeMap::<String, BTreeSet<String>>::new();
            let mut sampled = 0;
            while let Some(row) = cur.try_next().await? {
                sampled += 1;
                for field in row.get_array("fields")? {
                    let f = field
                        .as_document()
                        .ok_or_else(|| anyhow::anyhow!("字段格式错误"))?;
                    types
                        .entry(f.get_str("name")?.into())
                        .or_default()
                        .insert(f.get_str("type")?.into());
                }
            }
            let fields = types
                .into_iter()
                .map(|(name, types)| json!({"name":name,"types":types}))
                .collect::<Vec<_>>();
            return Ok(
                json!({"fields":fields,"sampled_documents":sampled,"inferred":true,"cached":false}),
            );
        }
        let grid = client.execute_sql(p, sql.as_deref().unwrap()).await?;
        let note = grid
            .cols
            .iter()
            .position(|s| s.eq_ignore_ascii_case("comment") || s.eq_ignore_ascii_case("note"));
        let fields = grid
            .rows
            .iter()
            .map(|row| {
                let mut field = json!({"name":row.first(),"type":row.get(1)});
                if let Some(text) = note
                    .and_then(|i| row.get(i))
                    .and_then(Option::as_deref)
                    .filter(|s| !s.is_empty())
                {
                    field["comment"] = json!(text);
                }
                field
            })
            .collect::<Vec<_>>();
        Ok::<_, anyhow::Error>(json!({"fields":fields,"truncated":grid.limited,"cached":false}))
    };
    read.await.map_err(|_| {
        *driver = None;
        anyhow::anyhow!("读取字段失败，请检查表和权限")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pg_metadata_is_bound_to_one_schema() {
        let p = Postgres.new_profile();
        let sql = describe_sql(&p, "audit", "events").unwrap();
        assert!(sql.contains("n.nspname='audit' AND c.relname='events'"));
        assert!(describe_sql(&p, "a'b", "events").is_err());
        assert!(describe_sql(&p, "public", "t;").is_err());
    }
    #[tokio::test]
    async fn expired_entries_and_other_schemas_cannot_hit() {
        let p = Postgres.new_profile();
        let mut cache = Cache::default();
        let key = ("public".to_owned(), "bad'name".to_owned());
        // An unsupported identifier fails before any network access on a miss.
        cache
            .0
            .insert(key.clone(), (Instant::now(), json!({"fields":[]})));
        assert!(
            cache
                .describe(&p, key.0.clone(), key.1.clone(), false, &mut None)
                .await
                .is_ok()
        );
        assert!(
            cache
                .describe(&p, "audit".into(), key.1.clone(), false, &mut None)
                .await
                .is_err()
        );
        cache.0.get_mut(&key).unwrap().0 -= TTL;
        assert!(
            cache
                .describe(&p, key.0.clone(), key.1.clone(), false, &mut None)
                .await
                .is_err()
        );
        assert!(cache.0.is_empty());
    }
}
