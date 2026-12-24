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
    pub fn fields(&mut self, ui: &mut Ui, height: f32) {
        let muted = brand::muted(ui);
        if self.values.is_empty() {
            ui.colored_label(muted, "此查询无需填写参数");
            return;
        }
        ui.label(
            RichText::new("参数值默认为文本，数字或布尔值请用 =42、=true。")
                .size(12.)
                .color(muted),
        );
        ScrollArea::vertical()
            .id_salt("parameters")
            .max_height(height)
            .show(ui, |ui| {
                for (key, value) in &mut self.values {
                    ui.horizontal(|ui| {
                        let label = ui
                            .allocate_ui_with_layout(
                                vec2(92., 32.),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.set_min_width(92.);
                                    ui.add(Label::new(key).truncate()).on_hover_text(key)
                                },
                            )
                            .inner;
                        ui.visuals_mut().widgets.inactive.bg_stroke =
                            Stroke::new(1_f32, muted.gamma_multiply(0.32));
                        let field = ui
                            .add(
                                TextEdit::singleline(value)
                                    .background_color(ui.visuals().faint_bg_color)
                                    .id_salt(key)
                                    .desired_width(f32::INFINITY)
                                    .margin(Margin::symmetric(10, 6))
                                    .hint_text("输入参数值"),
                            )
                            .labelled_by(label.id);
                        if !self.focused {
                            field.request_focus();
                            self.focused = true;
                        }
                    });
                }
            });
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
        let r = Modal::new(Id::new("bind"))
            .frame(
                Frame::window(&c.style())
                    .inner_margin(18)
                    .corner_radius(14.),
            )
            .show(c, |ui| {
                ui.set_width(406.);
                ui.spacing_mut().item_spacing.y = 6.;
                ui.heading("模板参数");
                let table = spec(&self.sql)
                    .ok()
                    .and_then(|v| v["table"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                let target = format!(
                    "{} / {} / {} · {}",
                    self.p.name, self.p.db, table, self.title
                );
                ui.add(
                    Label::new(RichText::new(&target).color(brand::muted(ui)).size(13.)).truncate(),
                )
                .on_hover_text(target);
                ui.separator();
                if f.focused {
                    run = c.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                }
                let max_height = (c.screen_rect().height()
                    - if f.error.is_empty() { 180. } else { 208. })
                .clamp(38., 160.);
                f.fields(ui, max_height);
                if !f.error.is_empty() {
                    ui.add(
                        Label::new(RichText::new(&f.error).color(ui.visuals().error_fg_color))
                            .truncate(),
                    )
                    .on_hover_text(&f.error);
                }
                ui.separator();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    run |= primary(ui, "执行查询").clicked();
                    cancel = ui.add_sized([76., 30.], Button::new("取消")).clicked();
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

#[test]
fn quick_template_keeps_actions_visible_with_many_parameters() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    for visuals in [Visuals::light(), Visuals::dark()] {
        let c = Context::default();
        c.set_visuals(visuals);
        let sql = r#"@query {"table":"devices","filter":{"id":"{{long_device_identifier}}","a":"{{region}}","b":"{{since}}","c":"{{until}}"}}"#;
        let mut tab = Tab::new(
            Postgres.new_profile(),
            "设备查询".repeat(40),
            sql.into(),
            String::new(),
            None,
            1,
        );
        let mut form = Form::default();
        form.add(sql).unwrap();
        form.error = "请填写 long_device_identifier".into();
        tab.form = Some(form);
        let screen = Rect::from_min_size(Pos2::ZERO, quick::EDITOR);
        let draw = |tab: &mut Tab| {
            c.run(
                RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |c| tab.parameters(c, &rt),
            )
        };
        draw(&mut tab);
        draw(&mut tab);
        let shapes = draw(&mut tab).shapes;
        for label in [
            "模板参数",
            "请填写 long_device_identifier",
            "取消",
            "执行查询",
        ] {
            assert!(shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == label && screen.contains_rect(t.visual_bounding_rect()))), "{label}");
        }
    }
}
