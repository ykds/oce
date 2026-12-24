use super::*;
use anyhow::{Context as _, Result, ensure};
use serde_json::Value;
use std::collections::BTreeMap;
pub mod mongo;
#[cfg(test)]
mod tests;
pub mod write;
type Row = Vec<Option<String>>;

#[derive(Default)]
pub struct Edit {
    pub rows: BTreeMap<usize, Row>,
    active: Option<Input>,
    pub notice: String,
    prompt: Option<Action>,
    saving: Option<mpsc::Receiver<(usize, Option<String>)>>,
    pub redraw: Option<usize>,
    add: Option<(usize, String, String)>,
}
struct Input {
    row: usize,
    col: usize,
    path: String,
    initial: String,
    text: String,
    focus: bool,
    seen: bool,
}
#[derive(Clone, Copy)]
pub enum Action {
    Refresh,
    Save,
    Page(usize),
    Run,
}
impl Edit {
    pub fn set_null(&mut self, g: &Grid, i: usize, j: usize) {
        if !self.busy() && self.finish(g) {
            self.stage(g, i, j, None)
        }
    }
    pub fn editing(&self, row: usize, path: &str) -> bool {
        self.active
            .as_ref()
            .is_some_and(|a| a.row == row && a.path == path)
    }
    pub fn undo(&mut self, g: &Grid, i: usize) {
        if self.busy() {
            return;
        }
        if self.active.as_ref().is_some_and(|a| a.row == i) {
            self.active = None
        }
        if self.finish(g) {
            self.rows.remove(&i);
            self.redraw = Some(i);
        }
    }
    pub fn busy(&self) -> bool {
        self.saving.is_some()
    }
    pub fn blocking(&self) -> bool {
        self.active.is_some()
            || self.prompt.is_some()
            || self.busy()
            || self.add.is_some()
            || !self.notice.is_empty()
    }
    pub fn dirty(&self) -> bool {
        !self.rows.is_empty() || self.active.as_ref().is_some_and(|a| a.initial != a.text)
    }
    pub fn row<'a>(&'a self, g: &'a Grid, i: usize) -> &'a Row {
        self.rows.get(&i).unwrap_or(&g.rows[i])
    }
    fn stage(&mut self, g: &Grid, i: usize, j: usize, value: Option<String>) {
        let row = self.rows.entry(i).or_insert_with(|| g.rows[i].clone());
        row[j] = value;
        if *row == g.rows[i] {
            self.rows.remove(&i);
        }
        self.redraw = Some(i);
    }
    pub fn begin(&mut self, g: &Grid, engine: config::Engine, i: usize, j: usize, path: &str) {
        if self.busy() || !self.finish(g) {
            return;
        }
        let Some(target) = &g.target else {
            self.notice = match engine {
                TDengine => "当前 TDengine 连接不支持行内修改，不会用同时间戳插入覆盖原数据。",
                MongoDB => "聚合结果不可编辑，请用筛选条件查询包含 _id 的原始文档。",
                ClickHouse => "需要单表 SELECT * 和可定位的 MergeTree 主键。复杂查询结果不可修改。",
                Postgres => "无法定位原记录，请查询单张表并包含完整主键。",
            }
            .into();
            return;
        };
        if target.keys.contains(&j) || target.locked.contains(&j) {
            self.notice = "主键、排序键、生成列或不支持的列类型不能直接修改。".into();
            return;
        }
        let row = self.row(g, i);
        let initial = if engine == MongoDB {
            if let Err(e) = mongo::editable(path) {
                self.notice = e.to_string();
                return;
            }
            let Ok(v) = mongo::original(row) else { return };
            if v.get("_id").is_none() {
                self.notice = "缺少 _id，无法更新文档。".into();
                return;
            }
            let Some(value) = v.pointer(path) else { return };
            mongo::input(value)
        } else {
            row[j].clone().unwrap_or_default()
        };
        self.active = Some(Input {
            row: i,
            col: j,
            path: path.into(),
            text: initial.clone(),
            initial,
            focus: true,
            seen: true,
        });
    }
    pub fn finish(&mut self, g: &Grid) -> bool {
        let Some(mut a) = self.active.take() else {
            return true;
        };
        if a.initial == a.text {
            return true;
        }
        let next = if a.path.is_empty() {
            a.text
        } else {
            let result = (|| -> Result<String> {
                let mut doc = mongo::original(self.row(g, a.row))?;
                let v = doc.pointer_mut(&a.path).context("字段已变化")?;
                *v = mongo::convert(v, &a.text)?;
                Ok(doc.to_string())
            })();
            match result {
                Ok(v) => v,
                Err(e) => {
                    self.notice = format!("格式不正确：{e}");
                    a.focus = true;
                    self.active = Some(a);
                    return false;
                }
            }
        };
        self.stage(g, a.row, a.col, Some(next));
        true
    }
    pub fn input(
        &mut self,
        ui: &mut Ui,
        g: &Grid,
        r: Rect,
        i: usize,
        j: usize,
        path: &str,
    ) -> bool {
        let Some(a) = &mut self.active else {
            return false;
        };
        if (a.row, a.col, a.path.as_str()) != (i, j, path) {
            return false;
        }
        a.seen = true;
        let id = ui.id().with(("value", i, j, path));
        let cancel = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let r = r.shrink2(vec2(2., 1.));
        ui.painter().rect(
            r,
            5.,
            ui.visuals().extreme_bg_color,
            Stroke::new(1_f32, brand::accent(ui)),
            StrokeKind::Inside,
        );
        let resp = ui.put(
            r.shrink2(vec2(5., 0.)),
            TextEdit::singleline(&mut a.text)
                .id(id)
                .frame(false)
                .font(FontId::monospace(13.))
                .desired_width(r.width())
                .vertical_align(Align::Center),
        );
        if !self.notice.is_empty() {
            return true;
        }
        if cancel {
            self.active = None;
        } else if a.focus {
            a.focus = false;
            resp.request_focus();
            if let Some(mut state) = TextEdit::load_state(ui.ctx(), id) {
                state.cursor.set_char_range(Some(text::CCursorRange::two(
                    text::CCursor::new(0),
                    text::CCursor::new(a.text.chars().count()),
                )));
                state.store(ui.ctx(), id);
            }
        } else if resp.lost_focus() || !resp.has_focus() {
            self.finish(g);
        }
        true
    }
    pub fn frame_start(&mut self) {
        if let Some(a) = &mut self.active {
            a.seen = false;
        }
    }
    pub fn frame_end(&mut self, ui: &Ui, g: &Grid) {
        if self.active.as_ref().is_some_and(|a| !a.seen) && self.notice.is_empty() {
            self.finish(g);
        }
        if self.redraw.is_some()
            || (self.notice.is_empty() && self.active.as_ref().is_some_and(|a| a.focus))
        {
            ui.ctx().request_repaint();
        }
    }
    pub fn field_action(&mut self, g: &Grid, i: usize, path: &str, add: bool) {
        if self.busy() || !self.finish(g) {
            return;
        }
        if add {
            self.add = Some((i, String::new(), String::new()));
            return;
        }
        if mongo::editable(path).is_err() {
            return;
        }
        if let Ok(mut doc) = mongo::original(self.row(g, i)) {
            let name = path[1..].replace("~1", "/").replace("~0", "~");
            if let Some(map) = doc.as_object_mut() {
                map.remove(&name);
            }
            self.stage(g, i, 0, Some(doc.to_string()));
        }
    }
}
impl Tab {
    pub fn edit_action(&mut self, action: Action, rt: &tokio::runtime::Runtime, c: &Context) {
        if self.edit.busy() || self.job.is_some() {
            return;
        }
        if !self.edit.finish(&self.grid) {
            return;
        }
        if self.edit.dirty() {
            self.edit.prompt = Some(action);
            return;
        }
        match action {
            Action::Save => (),
            Action::Refresh => self.retry_page(rt, c),
            Action::Page(index) => self.load_page(rt, c, index),
            Action::Run => self.execute_query(rt, c),
        }
    }
    pub fn run(&mut self, rt: &tokio::runtime::Runtime, c: &Context) {
        self.edit_action(Action::Run, rt, c)
    }
    fn retry_page(&mut self, rt: &tokio::runtime::Runtime, c: &Context) {
        if let Some(page) = &self.page {
            self.load_page(rt, c, page.index)
        } else if let Some((q, collection)) = self.replay.clone() {
            self.clear_result();
            self.status = "执行中…".into();
            self.replay = Some((q.clone(), collection.clone()));
            self.job = Some(start(
                rt,
                c,
                self.p.clone(),
                q,
                collection,
                db::Request::Query,
            ));
        }
    }
    pub fn edit_buttons(&mut self, ui: &mut Ui, rt: &tokio::runtime::Runtime) {
        let ready = self.job.is_none() && !self.edit.busy();
        let count = self.edit.rows.len()
            + usize::from(
                self.edit
                    .active
                    .as_ref()
                    .is_some_and(|a| a.initial != a.text && !self.edit.rows.contains_key(&a.row)),
            );
        let label = if self.edit.busy() {
            "提交中…".into()
        } else if count == 0 {
            "确认".into()
        } else {
            format!("确认 · {count}")
        };
        if ui
            .add_enabled(
                ready && self.edit.dirty(),
                Button::new(RichText::new(label).color(brand::accent(ui))),
            )
            .on_hover_text("确认后写入数据库")
            .clicked()
        {
            self.edit_action(Action::Save, rt, ui.ctx());
        }
        if ui
            .add_enabled(
                ready && (self.page.is_some() || self.replay.is_some()),
                Button::new("刷新"),
            )
            .on_hover_text("按上次查询重新加载本页")
            .clicked()
        {
            self.edit_action(Action::Refresh, rt, ui.ctx());
        }
    }
    fn save(&mut self, rt: &tokio::runtime::Runtime, c: &Context) {
        let Some(target) = self.grid.target.clone() else {
            return;
        };
        let batch = write::Batch {
            target,
            cols: self.grid.cols.clone(),
            changes: self
                .edit
                .rows
                .iter()
                .map(|(&i, row)| (i, self.grid.rows[i].clone(), row.clone()))
                .collect(),
        };
        let (tx, rx) = mpsc::channel();
        self.edit.saving = Some(rx);
        let ctx = c.clone();
        let p = self.p.clone();
        rt.spawn(async move {
            let mut done = 0;
            let err =
                match tokio::time::timeout(Duration::from_secs(90), batch.apply(&p, &mut done))
                    .await
                {
                    Ok(r) => r.err().map(|e| format!("{e:#}")),
                    Err(_) => Some("提交超时，写入状态未知，请刷新核对。".into()),
                };
            let _ = tx.send((done, err));
            ctx.request_repaint();
        });
    }
    pub fn edit_dialog(&mut self, c: &Context, rt: &tokio::runtime::Runtime) {
        if let Some(rx) = &self.edit.saving {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Ok((_, None)) => {
                    self.edit.saving = None;
                    self.retry_page(rt, c);
                    return;
                }
                result => {
                    let (n, err) = result.unwrap_or((0, Some("提交中断，请刷新核对。".into())));
                    for _ in 0..n {
                        if let Some((i, row)) = self.edit.rows.pop_first() {
                            self.grid.rows[i] = row;
                        }
                    }
                    self.edit.saving = None;
                    self.edit.notice = format!(
                        "已确认写入 {n} 行，其余修改仍保留。\n{}",
                        err.unwrap_or_default()
                    );
                }
            }
        }
        let id = Id::new(("result-dialog", self.id));
        let modal = || {
            Modal::new(id).frame(
                Frame::window(&c.style())
                    .inner_margin(18)
                    .corner_radius(14.),
            )
        };
        if !self.edit.notice.is_empty() {
            let r = modal().show(c, |ui| {
                ui.set_width(348.);
                ui.label(&self.edit.notice);
                ui.add_space(8.);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.button("知道了").clicked()
                })
                .inner
            });
            if r.inner || r.should_close() {
                self.edit.notice.clear();
                c.request_repaint();
            }
            return;
        }
        if let Some((index, name, value)) = &mut self.edit.add {
            let r = modal().show(c, |ui| {
                ui.set_width(338.);
                ui.heading("添加字段");
                ui.label("字段名");
                ui.add(
                    TextEdit::singleline(name)
                        .desired_width(f32::INFINITY)
                        .margin(6),
                );
                ui.label("JSON 值");
                ui.add(
                    TextEdit::singleline(value)
                        .desired_width(f32::INFINITY)
                        .margin(6)
                        .hint_text("例如 42、true 或 \"文本\""),
                );
                ui.separator();
                choices(ui, "添加到草稿", false)
            });
            if r.inner == Some(true) {
                let added = (|| -> Result<String> {
                    ensure!(
                        !name.is_empty() && !name.starts_with('$') && !name.contains(['.', '\0']),
                        "字段名无效"
                    );
                    let v: Value = serde_json::from_str(value)
                        .context("请填写有效的 JSON 值，字符串需加双引号")?;
                    let i = *index;
                    let mut doc =
                        mongo::original(self.edit.rows.get(&i).unwrap_or(&self.grid.rows[i]))?;
                    ensure!(doc.get(name.as_str()).is_none(), "字段已存在");
                    doc[name.as_str()] = mongodb::bson::Bson::try_from(v)?.into_canonical_extjson();
                    Ok(doc.to_string())
                })();
                match added {
                    Ok(raw) => {
                        let i = *index;
                        self.edit.add = None;
                        self.edit.stage(&self.grid, i, 0, Some(raw));
                    }
                    Err(e) => self.edit.notice = e.to_string(),
                }
            } else if r.inner.is_some() || r.should_close() {
                self.edit.add = None
            }
            return;
        }
        let Some(action) = self.edit.prompt else {
            return;
        };
        let save = matches!(action, Action::Save);
        let r = modal().show(c, |ui| {
            ui.set_width(356.);
            ui.heading(if save {
                "确认写入数据库？"
            } else {
                "放弃本页修改？"
            });
            ui.add_space(6.);
            let n = self.edit.rows.len();
            if save {
                let source = &self.grid.target.as_ref().unwrap().table;
                ui.label(format!(
                    "{} / {} / {}\n即将更新 {n} 条记录，提交后无法撤销。",
                    self.p.name, self.p.db, source
                ));
                if self.p.engine == ClickHouse {
                    ui.label(
                        "ClickHouse 按条件逐行更新。并发写入可能影响相同键的记录，无法整批回滚。",
                    );
                }
                if self.p.engine == MongoDB {
                    ui.label("MongoDB 逐条提交，失败时已成功的文档会保留。");
                }
            } else {
                ui.label(format!("有 {n} 条记录尚未提交，继续会丢失本页草稿。"));
            }
            ui.add_space(10.);
            choices(
                ui,
                match action {
                    Action::Save => "确认写入",
                    Action::Refresh => "放弃并刷新",
                    Action::Page(_) => "放弃并翻页",
                    Action::Run => "放弃并执行",
                },
                !save,
            )
        });
        if r.inner.is_some() || r.should_close() {
            self.edit.prompt = None;
        }
        if r.inner == Some(true) {
            if save {
                self.save(rt, c)
            } else {
                match action {
                    Action::Run => self.execute_query(rt, c),
                    Action::Refresh => self.retry_page(rt, c),
                    Action::Page(index) => self.load_page(rt, c, index),
                    Action::Save => unreachable!(),
                }
            }
        }
    }
}
fn choices(ui: &mut Ui, label: &str, discard: bool) -> Option<bool> {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 30.),
        Layout::right_to_left(Align::Center),
        |ui| {
            let action = if discard {
                ui.button(RichText::new(label).color(ui.visuals().error_fg_color))
            } else {
                primary(ui, label)
            };
            if action.clicked() {
                Some(true)
            } else if ui.button("取消").clicked() {
                Some(false)
            } else {
                None
            }
        },
    )
    .inner
}
