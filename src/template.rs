use anyhow::{Result, ensure};
use serde_json::{Value, json};
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn binding() {
        let t =
            r#"@query {"table":"events","filter":{"id":"{{device}}","ts":{"$gte":"{{since}}"}}}"#;
        assert_eq!(
            bind(t, &json!({"device":"001","since":12})).unwrap()["filter"],
            json!({"id":"001","ts":{"$gte":12}})
        );
        for args in [
            json!({}),
            json!({"device":{"$ne":1},"since":2}),
            json!({"device":"test","since":0,"other":2}),
        ] {
            assert!(bind(t, &args).is_err());
        }
        assert!(bind("DELETE FROM devices", &json!({})).is_err());
    }
}
use crate::{mcp::query, *};
use std::collections::{BTreeMap, BTreeSet};
pub fn structured(s: &str) -> bool {
    s.trim_start().starts_with("@query")
}
fn walk(v: &mut Value, names: &mut BTreeSet<String>, args: Option<&Value>) -> Result<()> {
    match v {
        Value::Array(a) => {
            for x in a {
                walk(x, names, args)?
            }
        }
        Value::Object(o) => {
            for (k, x) in o {
                ensure!(!k.contains("{{"), "字段名不能参数化");
                walk(x, names, args)?
            }
        }
        Value::String(s) if s.contains("{{") => {
            let key = s
                .strip_prefix("{{")
                .and_then(|s| s.strip_suffix("}}"))
                .unwrap_or("");
            ensure!(
                !key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || c == '_'),
                "占位符应为完整的参数值，如 {{{{id}}}}"
            );
            names.insert(key.to_string());
            if let Some(args) = args {
                let value = &args[key];
                ensure!(
                    matches!(value, Value::String(_) | Value::Number(_) | Value::Bool(_)),
                    "参数 {key} 需要文本、数字或布尔值"
                );
                *v = value.clone();
            }
        }
        _ => (),
    }
    Ok(())
}
fn parse(s: &str, args: Option<&Value>) -> Result<(Value, BTreeSet<String>)> {
    let mut v: Value = serde_json::from_str(
        s.trim_start()
            .strip_prefix("@query")
            .ok_or_else(|| anyhow::anyhow!("需要 @query 模板"))?,
    )?;
    ensure!(
        v["table"].as_str().is_some_and(|s| !s.is_empty()),
        "请填写 table"
    );
    let mut names = BTreeSet::new();
    if let Some(filter) = v.get_mut("filter") {
        walk(filter, &mut names, args)?;
    }
    let _: query::Query = serde_json::from_value(v.clone())?;
    Ok((v, names))
}
pub fn spec(s: &str) -> Result<Value> {
    Ok(parse(s, None)?.0)
}
pub fn names(s: &str) -> Result<BTreeSet<String>> {
    Ok(parse(s, None)?.1)
}
pub fn bind(s: &str, args: &Value) -> Result<Value> {
    let (v, names) = parse(s, Some(args))?;
    ensure!(
        args.as_object().is_some_and(|o| o.len() == names.len()),
        "参数数量不匹配"
    );
    Ok(v)
}
pub fn compile(p: &Profile, s: &str, args: &Value) -> Result<(String, String)> {
    let mut q: query::Query = serde_json::from_value(bind(s, args)?)?;
    if q.schema.is_empty() && p.engine == Postgres {
        q.schema = "public".into();
    }
    q.validate(p)?;
    let text = if p.engine == MongoDB {
        let stages = q.stages()?;
        serde_json::to_string(
            &mongodb::bson::Bson::Array(
                stages
                    .into_iter()
                    .map(mongodb::bson::Bson::Document)
                    .collect(),
            )
            .into_canonical_extjson(),
        )?
    } else {
        q.desktop_sql(p)?
    };
    Ok((text, q.table))
}
#[derive(Default)]
pub struct Form {
    values: BTreeMap<String, String>,
    focused: bool,
    pub error: String,
}
impl Form {
    pub fn add(&mut self, s: &str) -> Result<()> {
        for k in names(s)? {
            self.values.entry(k).or_default();
        }
        Ok(())
    }
    pub fn fields(&mut self, ui: &mut Ui) {
        if !self.values.is_empty() {
            ui.weak("直接输入文本，数字或布尔值加 = 前缀，如 =42");
        }
        ScrollArea::vertical().max_height(130.).show(ui, |ui| {
            for (key, value) in &mut self.values {
                ui.horizontal(|ui| {
                    ui.label(key);
                    let field = ui.text_edit_singleline(value);
                    if !self.focused {
                        field.request_focus();
                        self.focused = true;
                    }
                });
            }
        });
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
    }
    pub fn args(&self, s: &str) -> Result<Value> {
        let mut out = json!({});
        for k in names(s)? {
            let v = self
                .values
                .get(&k)
                .ok_or_else(|| anyhow::anyhow!("模板已改变，请重新打开"))?;
            ensure!(!v.is_empty(), "请填写 {k}");
            out[&k] = if let Some(raw) = v.strip_prefix('=') {
                serde_json::from_str(raw)?
            } else {
                json!(v)
            };
        }
        Ok(out)
    }
}
impl Tab {
    pub fn parameters(&mut self, c: &Context, rt: &tokio::runtime::Runtime) {
        let Some(mut f) = self.form.take() else {
            return;
        };
        let mut cancel = false;
        let mut run = false;
        let r = Modal::new(Id::new("bind")).show(c, |ui| {
            ui.set_width(340.);
            ui.heading("模板参数");
            ui.label(format!("{} / {} · {}", self.p.name, self.p.db, self.title));
            if let Ok(v) = spec(&self.sql) {
                ui.weak(format!(
                    "目标表 / 集合   {}",
                    v["table"].as_str().unwrap_or_default()
                ));
            }
            if f.focused {
                run = c.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
            }
            f.fields(ui);
            ui.horizontal(|ui| {
                cancel = ui.button("取消").clicked();
                run |= ui.button("执行查询").clicked();
            });
        });
        if cancel || r.should_close() {
            return;
        }
        if run {
            match f
                .args(&self.sql)
                .and_then(|a| compile(&self.p, &self.sql, &a))
            {
                Ok((sql, table)) => {
                    if self.p.engine == MongoDB && self.table != table {
                        f.error = "模板 table 必须与集合名一致".into();
                        self.form = Some(f);
                        return;
                    }
                    self.launch_template(rt, c, sql, table);
                    return;
                }
                Err(e) => f.error = e.to_string(),
            }
        }
        self.form = Some(f);
    }
    pub fn launch_template(
        &mut self,
        rt: &tokio::runtime::Runtime,
        c: &Context,
        sql: String,
        table: String,
    ) {
        self.clear_result();
        self.status = "执行中…".into();
        self.record = Some(self.sql.clone());
        self.job = Some(start(rt, c, self.p.clone(), sql, table, db::Request::Query));
    }
}

#[test]
fn templates_compile_with_exact_limits_and_no_writes() {
    let spec = r#"@query {"table":"events","filter":{"id":"{{id}}"},"limit":5}"#;
    for engine in [Postgres, ClickHouse, TDengine, MongoDB] {
        let p = engine.new_profile();
        let (sql, table) = compile(&p, spec, &json!({"id":"001"})).unwrap();
        assert_eq!(table, "events");
        if engine == MongoDB {
            assert!(paging::mongo_read(&sql, false));
            assert!(sql.contains("$match") && sql.contains("$limit"));
            assert!(
                compile(
                    &p,
                    r#"@query {"table":"events","pipeline":[{"$out":"x"}]}"#,
                    &json!({})
                )
                .is_err()
            );
        } else {
            assert!(sql.ends_with(" LIMIT 5") && sql.contains("'001'"));
            assert!(compile(&p, spec, &json!({"id":"x' OR 1=1 --"})).is_err());
        }
    }
}
