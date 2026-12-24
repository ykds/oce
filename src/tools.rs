use super::*;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn export_dialog_options() {
        let ctx = Context::default();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut tab = Tab::new(
            Postgres.new_profile(),
            "".into(),
            "".into(),
            "".into(),
            None,
            1,
        );
        tab.export = Some(Export::new());
        let render = |tab: &mut Tab, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 600.))),
                    events,
                    ..Default::default()
                },
                |ctx| tab.export_dialog(ctx, &rt),
            )
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    t.visual_bounding_rect().center(),
                )),
                _ => None,
            })
            .collect::<Vec<_>>()
        };
        let labels = |tab: &mut Tab| {
            render(tab, vec![]);
            render(tab, vec![])
        };
        let click = |tab: &mut Tab, name: &str| {
            let pos = labels(tab).into_iter().find(|(s, _)| s == name).unwrap().1;
            for pressed in [true, false] {
                render(
                    tab,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        let csv = labels(&mut tab);
        for name in ["导出格式", "导出范围", "保存位置", "当前页（0 行）"] {
            assert!(csv.iter().any(|(s, _)| s == name), "{name}");
        }
        assert!(!csv.iter().any(|(s, _)| s == "全部结果"));
        assert!(csv.iter().any(|(s, _)| s.contains("公式")));
        tab.page = Some(paging::Page::new("select 1".into(), String::new()));
        let action_position = |tab: &mut Tab| {
            labels(tab)
                .into_iter()
                .find(|(s, _)| s == "导出")
                .unwrap()
                .1
        };
        let before = action_position(&mut tab);
        tab.export.as_mut().unwrap().path = format!("{}结果.csv", "长路径 dir/".repeat(20));
        click(&mut tab, "JSON");
        assert!(tab.export.as_ref().unwrap().path.ends_with(".json"));
        assert!(!labels(&mut tab).iter().any(|(s, _)| s.contains("公式")));
        click(&mut tab, "全部结果");
        assert!(tab.export.as_ref().unwrap().all);
        assert!(labels(&mut tab).iter().any(|(s, _)| s.contains("第一页")));
        assert!(action_position(&mut tab).distance(before) < 3.);
        click(&mut tab, "CSV");
        assert!(tab.export.as_ref().unwrap().path.ends_with(".csv"));
        click(&mut tab, "取消");
        assert!(tab.export.is_none());
    }
    #[test]
    fn units() {
        for v in [
            "1735689600",
            "1735689600000",
            "1735689600000000",
            "1735689600000000000",
        ] {
            assert!(stamp(v).unwrap().contains("2025-01-01 00:00:00"));
        }
        assert!(stamp("12345").is_none());
    }
    #[test]
    fn quoted_csv() {
        assert_eq!(csv(Some("a,\"b\nc")), "\"a,\"\"b\nc\"");
        assert_eq!(csv(None), "");
    }
    #[test]
    fn completion() {
        assert!(suggest("sel", &[], &[]).contains(&"SELECT".into()));
        assert!(
            suggest(
                "SELECT * FROM dev",
                &[("public".into(), "devices".into())],
                &[]
            )
            .contains(&"devices".into())
        );
    }
}
use chrono::{DateTime, Local, Utc};
use std::{
    io::{BufWriter, Write},
    path::Path,
};
pub fn stamp(s: &str) -> Option<String> {
    let s = s
        .trim_matches('"')
        .trim_start_matches("Long('")
        .trim_end_matches("')");
    let n = s.parse::<i64>().ok()?;
    let (unit, scale) = match s.trim_start_matches('-').len() {
        10 => ("秒", 1),
        13 => ("毫秒", 1000),
        16 => ("微秒", 1000000),
        19 => ("纳秒", 1000000000),
        _ => return None,
    };
    let dt = DateTime::<Utc>::from_timestamp(
        n.div_euclid(scale),
        (n.rem_euclid(scale) * (1000000000 / scale)) as u32,
    )?;
    Some(format!(
        "按{unit}转换\nUTC  {}\n本地  {}",
        dt.naive_utc(),
        dt.with_timezone(&Local)
    ))
}
fn csv(value: Option<&str>) -> String {
    value
        .map(|s| format!("\"{}\"", s.replace('"', "\"\"")))
        .unwrap_or_default()
}
fn write_grid(
    w: &mut impl Write,
    g: &Grid,
    mongo: bool,
    json: bool,
    first: &mut bool,
) -> anyhow::Result<()> {
    let line = |values: Vec<String>| values.join(",") + "\r\n";
    if *first && !json {
        w.write_all(line(g.cols.iter().map(|s| csv(Some(s))).collect()).as_bytes())?;
    }
    for row in &g.rows {
        if json {
            if !*first {
                w.write_all(b",\n")?;
            }
            if mongo {
                w.write_all(row[0].as_deref().unwrap_or("null").as_bytes())?;
            } else {
                serde_json::to_writer(&mut *w, row)?;
            }
        } else {
            w.write_all(line(row.iter().map(|s| csv(s.as_deref())).collect()).as_bytes())?;
        }
        *first = false;
    }
    Ok(())
}
pub struct ExportTask(
    mpsc::Receiver<anyhow::Result<usize>>,
    tokio::task::JoinHandle<()>,
);
impl Drop for ExportTask {
    fn drop(&mut self) {
        self.1.abort();
    }
}
pub struct Export {
    pub path: String,
    pub all: bool,
    pub json: bool,
    pub error: String,
}
impl Export {
    pub fn new() -> Self {
        #[cfg(target_os = "macos")]
        let downloads = std::env::home_dir().map(|home| home.join("Downloads"));
        #[cfg(target_os = "windows")]
        let downloads = crate::windows::downloads()
            .or_else(|| std::env::home_dir().map(|home| home.join("Downloads")));
        Self {
            path: downloads
                .unwrap_or_default()
                .join(format!("oce-{}.csv", Local::now().format("%Y%m%d-%H%M%S")))
                .display()
                .to_string(),
            all: false,
            json: false,
            error: String::new(),
        }
    }
}
fn create(path: &Path) -> anyhow::Result<BufWriter<std::fs::File>> {
    #[cfg(target_os = "macos")]
    let file = config::new_file(path)?;
    #[cfg(target_os = "windows")]
    let file = crate::windows::create_export(path)?;
    Ok(BufWriter::new(file))
}
fn begin(w: &mut impl Write, cols: &[String], mongo: bool, json: bool) -> anyhow::Result<()> {
    if json {
        if !mongo {
            w.write_all(b"{\"columns\":")?;
            serde_json::to_writer(&mut *w, cols)?;
            w.write_all(b",\"rows\":")?;
        }
        w.write_all(b"[")?;
    }
    Ok(())
}
fn end(w: &mut impl Write, mongo: bool, json: bool) -> anyhow::Result<()> {
    if json {
        w.write_all(if mongo { b"]" } else { b"]}" })?;
    }
    w.flush()?;
    Ok(())
}
impl Tab {
    pub fn export_dialog(&mut self, c: &Context, rt: &tokio::runtime::Runtime) {
        let Some(mut e) = self.export.take() else {
            return;
        };
        let mut cancel = false;
        let mut save = false;
        let r = Modal::new(Id::new("export"))
            .frame(
                Frame::window(&c.style())
                    .inner_margin(22)
                    .corner_radius(16.),
            )
            .show(c, |ui| {
                ui.set_width(436.);
                ui.spacing_mut().item_spacing.y = 5.;
                let muted = brand::muted(ui);
                ui.horizontal(|ui| {
                    ui.heading("导出查询结果");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        cancel = ui
                            .add(
                                Button::new(RichText::new("×").size(19.).color(muted)).frame(false),
                            )
                            .on_hover_text("关闭")
                            .clicked();
                    });
                });
                let source = if self.p.db.is_empty() {
                    self.p.name.clone()
                } else {
                    format!("{} / {}", self.p.name, self.p.db)
                };
                ui.add(Label::new(RichText::new(&source).color(muted)).truncate())
                    .on_hover_text(source);

                ui.add_space(11.);
                ui.label(RichText::new("导出格式").size(13.).color(muted));
                ui.horizontal(|ui| {
                    Frame::new()
                        .fill(ui.visuals().faint_bg_color)
                        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                        .corner_radius(9.)
                        .inner_margin(3)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 2.;
                            for (json, name) in [(false, "CSV"), (true, "JSON")] {
                                let selected = e.json == json;
                                let label = if selected {
                                    RichText::new(format!("✓  {name}"))
                                        .color(ui.visuals().selection.stroke.color)
                                        .strong()
                                } else {
                                    RichText::new(name)
                                };
                                let button = Button::new(label)
                                    .selected(selected)
                                    .corner_radius(6.)
                                    .stroke(Stroke::NONE);
                                if ui.add_sized([94., 29.], button).clicked() && !selected {
                                    e.json = json;
                                    e.path = Path::new(&e.path)
                                        .with_extension(if json { "json" } else { "csv" })
                                        .display()
                                        .to_string();
                                    e.error.clear();
                                }
                            }
                        });
                });

                ui.add_space(11.);
                ui.label(RichText::new("导出范围").size(13.).color(muted));
                ui.horizontal(|ui| {
                    ui.radio_value(
                        &mut e.all,
                        false,
                        format!("当前页（{} 行）", self.grid.rows.len()),
                    );
                    if self.page.is_some() {
                        ui.add_space(10.);
                        ui.radio_value(&mut e.all, true, "全部结果");
                    }
                });
                let scope = if e.all {
                    "从第一页逐页重查，请确保排序唯一且稳定。中断可能留下不完整文件。"
                } else {
                    "仅导出当前页已加载的数据，不重新查询。"
                };
                ui.label(RichText::new(scope).size(12.).color(muted));

                ui.add_space(11.);
                if field(ui, ui.available_width(), "保存位置", &mut e.path, false).changed() {
                    e.error.clear();
                }
                if !e.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &e.error);
                }
                ui.label(
                    RichText::new("按数据库原值写入新文件，不覆盖已有文件。")
                        .size(13.)
                        .color(muted),
                );
                if e.json {
                    let format = if self.p.engine == MongoDB {
                        "JSON 文件保存为文档数组。"
                    } else {
                        "JSON 文件包含列名（columns）和数据行（rows）。"
                    };
                    ui.label(RichText::new(format).size(13.).color(muted));
                } else {
                    ui.horizontal(|ui| {
                        ui.colored_label(ui.visuals().warn_fg_color, "⚠");
                        ui.label(
                            RichText::new("用表格软件打开 CSV 时，公式可能被执行。").size(13.),
                        );
                    });
                }
                ui.add_space(9.);
                ui.separator();
                ui.add_space(5.);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    save = primary(ui, "导出").clicked();
                    cancel |= ui.add_sized([76., 30.], Button::new("取消")).clicked();
                });
            });
        if cancel || r.should_close() {
            return;
        }
        if save {
            let mongo = self.p.engine == MongoDB;
            let json = e.json;
            let result = (|| -> anyhow::Result<()> {
                let mut w = create(Path::new(&e.path))?;
                begin(&mut w, &self.grid.cols, mongo, json)?;
                if e.all
                    && let Some(page) = &self.page
                {
                    let p = self.p.clone();
                    let q = page.query.clone();
                    let table = page.collection.clone();
                    let cols = self.grid.cols.clone();
                    let (tx, rx) = mpsc::channel();
                    let ctx = c.clone();
                    self.exporting = Some(ExportTask(
                        rx,
                        rt.spawn(async move {
                            let done = async {
                                let mut count = 0;
                                let mut first = true;
                                loop {
                                    let mut grid = tokio::time::timeout(
                                        Duration::from_secs(65),
                                        db::execute(
                                            p.clone(),
                                            q.clone(),
                                            table.clone(),
                                            db::Request::Page(count),
                                        ),
                                    )
                                    .await??;
                                    anyhow::ensure!(
                                        !grid.limited && grid.cols == cols,
                                        "结果截断或字段变化，导出不完整"
                                    );
                                    let more = grid.rows.len() > paging::SIZE;
                                    grid.rows.truncate(paging::SIZE);
                                    write_grid(&mut w, &grid, mongo, json, &mut first)?;
                                    count += grid.rows.len();
                                    if !more {
                                        break;
                                    }
                                }
                                end(&mut w, mongo, json)?;
                                Ok::<_, anyhow::Error>(count)
                            }
                            .await;
                            let _ = tx.send(done);
                            ctx.request_repaint();
                        }),
                    ));
                } else {
                    write_grid(&mut w, &self.grid, mongo, json, &mut true)?;
                    end(&mut w, mongo, json)?;
                    self.status = format!("已导出 {} 行", self.grid.rows.len());
                }
                Ok(())
            })();
            match result {
                Ok(()) => return,
                Err(err) => e.error = err.to_string(),
            }
        }
        self.export = Some(e);
    }
    pub fn export_button(&mut self, ui: &mut Ui) {
        if let Some(ExportTask(rx, task)) = &self.exporting {
            let status = match rx.try_recv() {
                Ok(Ok(n)) => format!("已导出 {n} 行"),
                Ok(Err(e)) => format!("导出不完整 · {e}"),
                Err(mpsc::TryRecvError::Disconnected) => "导出中断".into(),
                Err(_) => {
                    if !ui.button("停止导出").clicked() {
                        return;
                    }
                    task.abort();
                    "导出已中止，请检查文件".into()
                }
            };
            self.exporting = None;
            self.status = status;
        } else if ui
            .add_enabled(
                !self.edit.dirty() && !self.grid.rows.is_empty(),
                Button::new("导出"),
            )
            .on_hover_text("CSV / JSON · 请先处理待提交修改")
            .clicked()
        {
            self.export = Some(Export::new());
        }
    }
}
fn prefix(s: &str) -> &str {
    s.rsplit(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .unwrap_or("")
}
fn suggest(s: &str, objects: &[(String, String)], cols: &[String]) -> Vec<String> {
    let word = prefix(s);
    let before = &s[..s.len() - word.len()];
    let table = before.split_whitespace().next_back().is_some_and(|w| {
        ["from", "join", "into", "update", "table"].contains(&w.to_ascii_lowercase().as_str())
    });
    let mut list = Vec::new();
    let lower = word.to_lowercase();
    let mut add = |s: &str| {
        if s.to_lowercase().starts_with(&lower)
            && !s.eq_ignore_ascii_case(word)
            && !list.iter().any(|v| v == s)
        {
            list.push(s.to_owned());
        }
        list.len() >= 6
    };
    if !table {
        for col in cols {
            if add(col) {
                return list;
            }
        }
        let keywords = "SELECT FROM WHERE ORDER BY GROUP HAVING LIMIT OFFSET JOIN LEFT INNER ON AS DISTINCT COUNT SUM AVG MAX MIN AND OR NOT NULL IS IN LIKE BETWEEN DESC ASC CASE WHEN THEN ELSE END WITH UNION ALL INSERT INTO VALUES UPDATE SET DELETE";
        for kw in keywords.split_whitespace() {
            if add(kw) {
                return list;
            }
        }
    }
    for (schema, name) in objects {
        if (!schema.is_empty() && add(schema)) || add(name) {
            break;
        }
    }
    list
}
#[derive(Default)]
pub struct Complete {
    options: Vec<String>,
    cursor: text::CCursor,
    index: usize,
    accept: bool,
}
impl Complete {
    pub fn active(&self) -> bool {
        !self.options.is_empty()
    }
    pub fn keys(&mut self, ui: &Ui) {
        if self.options.is_empty() {
            return;
        }
        let complete = Hotkey::Complete.binding(ui.ctx());
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                self.options.clear();
            } else if complete.consume(i) {
                self.accept = true;
            } else if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                self.index = (self.index + 1) % self.options.len();
            } else if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                self.index = (self.index + self.options.len() - 1) % self.options.len();
            }
        });
    }
    pub fn show(
        &mut self,
        ui: &Ui,
        out: &mut text_edit::TextEditOutput,
        sql: &mut String,
        objects: &[(String, String)],
        cols: &[String],
    ) {
        // Tab and popup clicks can move egui focus before TextEdit reports its cursor.
        let caret = out
            .cursor_range
            .filter(|r| r.is_empty())
            .map(|r| r.primary)
            .or_else(|| self.active().then(|| out.galley.from_ccursor(self.cursor)));
        let Some(caret) = caret else {
            *self = Self::default();
            return;
        };
        if self.options.is_empty() && !out.response.changed() {
            return;
        }
        let cursor = caret.ccursor.index;
        let end = sql.char_indices().nth(cursor).map_or(sql.len(), |(i, _)| i);
        let before = &sql[..end];
        let word = prefix(before);
        if out.response.changed() {
            *self = Self::default();
            if word.is_empty()
                || word.starts_with(|c: char| c.is_ascii_digit())
                || sql.trim_start().starts_with("@query")
                || !before.matches('\'').count().is_multiple_of(2)
            {
                return;
            }
            self.cursor = caret.ccursor;
            self.options = suggest(before, objects, cols);
        }
        if self.options.is_empty() {
            return;
        }
        let at = out.galley_pos + out.galley.pos_from_cursor(&caret).left_bottom().to_vec2();
        Area::new(out.response.id.with("complete"))
            .order(Order::Foreground)
            .fixed_pos(at)
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    for (i, item) in self.options.iter().enumerate() {
                        if ui.selectable_label(i == self.index, item).clicked() {
                            self.index = i;
                            self.accept = true;
                        }
                    }
                    ui.small(format!(
                        "↑ ↓ 选择 · {} 补全",
                        Hotkey::Complete.label(ui.ctx())
                    ));
                });
            });
        if self.accept {
            let item = &self.options[self.index];
            let pos = cursor - word.chars().count() + item.chars().count();
            sql.replace_range(end - word.len()..end, item);
            out.state
                .cursor
                .set_char_range(Some(text::CCursorRange::one(text::CCursor::new(pos))));
            out.state.clone().store(ui.ctx(), out.response.id);
            out.response.request_focus();
            ui.ctx().request_repaint();
            *self = Self::default();
        } else if !out.response.has_focus() && !ui.input(|i| i.pointer.any_down())
            || ui.input(|i| {
                i.key_pressed(Key::ArrowLeft)
                    || i.key_pressed(Key::ArrowRight)
                    || i.key_pressed(Key::Enter)
                    || i.pointer.primary_clicked()
            })
        {
            *self = Self::default();
        }
    }
}

#[test]
fn json_export_preserves_duplicate_names_nulls_and_page_boundaries() {
    let mut g = Grid::default();
    g.cols = vec!["v".into(), "v".into()];
    g.rows = vec![vec![None, Some("NULL".into())]];
    let mut w = Vec::new();
    let mut first = true;
    begin(&mut w, &g.cols, false, true).unwrap();
    for _ in 0..2 {
        write_grid(&mut w, &g, false, true, &mut first).unwrap();
    }
    end(&mut w, false, true).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&w).unwrap(),
        serde_json::json!({"columns":["v","v"],"rows":[[null,"NULL"],[null,"NULL"]]})
    );
}
#[test]
fn tab_completes_in_editor_without_running_query() {
    let c = Context::default();
    let mut state = Complete::default();
    let mut sql = String::new();
    for events in [
        vec![],
        vec![Event::Text("sel".into())],
        vec![Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    ] {
        let _ = c.run(
            RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    state.keys(ui);
                    let mut out = TextEdit::multiline(&mut sql).code_editor().show(ui);
                    out.response.request_focus();
                    state.show(ui, &mut out, &mut sql, &[], &[]);
                });
            },
        );
    }
    assert_eq!(sql, "SELECT");
    assert!(!state.active());
}

#[test]
fn export_does_not_replace_files() -> anyhow::Result<()> {
    let path = std::env::temp_dir().join(format!("oce 数据 {}.csv", Postgres.new_profile().id));
    let mut w = create(&path)?;
    let mut grid = Grid::default();
    grid.cols = vec!["设备".into()];
    grid.rows = vec![vec![Some("a,b".into())]];
    write_grid(&mut w, &grid, false, false, &mut true)?;
    end(&mut w, false, false)?;
    #[cfg(target_os = "windows")]
    crate::windows::verify(w.get_ref())?;
    drop(w);
    assert!(create(&path).is_err());
    assert_eq!(std::fs::read_to_string(&path)?, "\"设备\"\r\n\"a,b\"\r\n");
    std::fs::remove_file(path)?;
    Ok(())
}
