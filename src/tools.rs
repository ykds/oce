use super::*;
mod save_dialog;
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
        for name in [
            "导出格式",
            "导出范围",
            "保存位置",
            "选择…",
            "当前页（0 行）",
        ] {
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
        let selected =
            std::env::temp_dir().join(format!("导出 数据 {}.csv", Postgres.new_profile().id));
        let e = tab.export.as_mut().unwrap();
        let original = e.path.clone();
        let (tx, rx) = mpsc::channel();
        e.picker = Some(rx);
        tx.send(None).unwrap();
        render(&mut tab, vec![]);
        assert_eq!(tab.export.as_ref().unwrap().path, original);
        let e = tab.export.as_mut().unwrap();
        e.error = "旧错误".into();
        let (tx, rx) = mpsc::channel();
        e.picker = Some(rx);
        tx.send(Some(selected.with_extension("").display().to_string()))
            .unwrap();
        render(&mut tab, vec![]);
        let e = tab.export.as_ref().unwrap();
        assert_eq!(Path::new(&e.path), selected);
        assert!(e.all && e.error.is_empty() && !selected.exists());
        click(&mut tab, "JSON");
        let selected = selected.with_extension("json");
        assert_eq!(Path::new(&tab.export.as_ref().unwrap().path), selected);
        click(&mut tab, "当前页（0 行）");
        click(&mut tab, "导出");
        assert!(tab.export.is_none());
        let contents = std::fs::read_to_string(&selected).unwrap();
        assert_eq!(contents, r#"{"columns":[],"rows":[]}"#);

        let mut duplicate = Export::new();
        duplicate.path = selected.display().to_string();
        tab.export = Some(duplicate);
        click(&mut tab, "导出");
        assert!(tab.export.as_ref().unwrap().error.contains("文件已存在"));
        assert_eq!(std::fs::read_to_string(&selected).unwrap(), contents);
        std::fs::remove_file(selected).unwrap();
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
    fn completion_matches_ordered_table_fragments() {
        let tables = [("public".into(), "vpp_test_device".into())];
        for input in ["vpp", "test", "device", "VPP_device", "test_dev", "est"] {
            assert_eq!(
                suggest(&format!("select * from {input}"), &tables, &[]),
                ["vpp_test_device"],
                "{input}"
            );
        }
        assert!(suggest("select * from device_vpp", &tables, &[]).is_empty());
        assert_eq!(
            suggest("select x, y from /* source */ vpp_device", &tables, &[]),
            ["vpp_test_device"]
        );
    }

    #[test]
    fn completion_limits_after_ranking_and_respects_schema() {
        let mut tables: Vec<_> = (0..10)
            .map(|n| ("archive".into(), format!("abc_device_{n}")))
            .collect();
        tables.extend([
            ("public".into(), "device_status".into()),
            ("public".into(), "vpp_test_device".into()),
            ("information_schema".into(), "device_info".into()),
        ]);
        let matches = suggest("select * from t join dev", &tables, &[]);
        assert_eq!(matches.len(), 6);
        assert_eq!(matches[0], "device_status");
        assert!(!matches.iter().any(|s| s == "device_info"));
        assert_eq!(
            suggest("select * from public.device", &tables, &[]),
            ["device_status", "vpp_test_device"]
        );
        assert_eq!(
            suggest("select * from information_schema.dev", &tables, &[]),
            ["device_info"]
        );
    }

    #[test]
    fn completion_loads_td_fields_before_first_query() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let ctx = Context::default();
        let mut app = App::new(&ctx);
        let mut p = TDengine.new_profile();
        p.db = "hps".into();
        p.host = "127.0.0.1".into();
        let listener = app
            .rt
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        p.port = listener.local_addr().unwrap().port();
        let mut catalog = Grid::default();
        catalog.rows.push(vec![Some("real_metric_stable".into())]);
        app.accept_verified(p.clone(), catalog);
        let server = app.rt.spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut body = vec![];
            let query = b"DESCRIBE `real_metric_stable`";
            while !body.ends_with(query) && body.len() < 4096 {
                if stream.read_buf(&mut body).await.unwrap() == 0 {
                    break;
                }
            }
            assert!(body.ends_with(query));
            let json =
                r#"{"code":0,"column_meta":[["field",8,64]],"data":[["time"],["load_vehicle"]]}"#;
            stream
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                        json.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            listener
        });
        let mut tab = Tab::new(p.clone(), "".into(), "".into(), "".into(), None, 1);
        let frame = |t: &mut Tab, events| {
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        t.complete.keys(ui);
                        let mut out = TextEdit::multiline(&mut t.sql).code_editor().show(ui);
                        out.response.request_focus();
                        t.complete_sql(ui, &mut out, &app.sessions, &app.rt);
                    });
                },
            );
        };
        frame(&mut tab, vec![]);
        frame(
            &mut tab,
            vec![Event::Text(
                "select * from real_metric_stable where t".into(),
            )],
        );
        frame(&mut tab, vec![Event::Text("i".into())]);
        for _ in 0..100 {
            if !tab.complete.options.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            frame(&mut tab, vec![]);
        }
        assert_eq!(tab.complete.options, ["time"]);
        assert!(tab.grid.cols.is_empty() && tab.job.is_none());
        let listener = app.rt.block_on(server).unwrap();
        let mut other = Tab::new(p.clone(), "".into(), "".into(), "".into(), None, 2);
        other.grid.cols.push("trailing_old_column".into());
        frame(
            &mut other,
            vec![Event::Text(
                "select * from real_metric_stable a where a.".into(),
            )],
        );
        assert_eq!(other.complete.options, ["time", "load_vehicle"]);
        assert!(
            app.rt
                .block_on(async {
                    tokio::time::timeout(Duration::from_millis(50), listener.accept()).await
                })
                .is_err()
        );
    }

    #[test]
    fn completion_after_alias_dot_does_not_need_a_prefix() {
        let fields = ["time".to_string(), "load_vehicle".to_string()];
        assert_eq!(
            suggest("select * from real_metric_stable a where a.", &[], &fields),
            fields
        );
        assert!(suggest("select * from t where 'a.", &[], &fields).is_empty());
    }

    #[test]
    fn completion_limits_candidates_to_sql_context() {
        let tables = [
            ("information_schema".into(), "udt_privileges".into()),
            ("public".into(), "users".into()),
        ];
        let cols = ["user_id".into(), "updated_at".into()];
        for sql in [
            "select * from t where u",
            "select * from t where t.u",
            "select * from t order by u",
            "select * from t join users u on u.u",
        ] {
            assert_eq!(suggest(sql, &tables, &cols), cols, "{sql}");
        }
        for sql in [
            "select * from t where u",
            "select * from t -- u",
            "select 'u",
            "select * from t /* u",
        ] {
            assert!(suggest(sql, &tables, &[]).is_empty(), "{sql}");
        }
        assert_eq!(suggest("select * from t wh", &tables, &cols), ["WHERE"]);
        assert_eq!(
            suggest("select * from t where user_id is n", &tables, &cols),
            ["NOT", "NULL"]
        );
        assert_eq!(suggest("select * from t; up", &tables, &cols), ["UPDATE"]);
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
    picker: Option<save_dialog::Pending>,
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
            picker: None,
            all: false,
            json: false,
            error: String::new(),
        }
    }

    fn extension(&self) -> &'static str {
        if self.json { "json" } else { "csv" }
    }

    fn choose(&mut self, ctx: &Context) {
        let path = Path::new(&self.path);
        let (dir, name) = if self.path.ends_with(std::path::is_separator) || path.is_dir() {
            (path, None)
        } else {
            (path.parent().unwrap_or(Path::new("")), path.file_name())
        };
        let filename = name.and_then(|n| n.to_str()).unwrap_or("oce");
        match save_dialog::choose(
            ctx,
            &dir.to_string_lossy(),
            &self.filename(filename),
            self.json,
        ) {
            Ok(rx) => self.picker = Some(rx),
            Err(err) => self.error = format!("无法打开保存对话框：{err}"),
        }
    }

    fn filename(&self, name: &str) -> String {
        let path = Path::new(name);
        let ext = self.extension();
        match path.extension().and_then(|s| s.to_str()) {
            Some(s) if s.eq_ignore_ascii_case(ext) => name.to_owned(),
            Some(s) if s.eq_ignore_ascii_case("csv") || s.eq_ignore_ascii_case("json") => {
                path.with_extension(ext).display().to_string()
            }
            _ => format!("{name}.{ext}"),
        }
    }

    fn poll_picker(&mut self) {
        let Some(rx) = &self.picker else { return };
        match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Ok(None) => (),
            Ok(Some(path)) if !path.is_empty() => {
                self.path = self.filename(&path);
                self.error.clear();
            }
            _ => self.error = "无法选择保存位置，请重试或手动输入路径。".into(),
        }
        self.picker = None;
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
        let picking = e.picker.is_some();
        e.poll_picker();
        let mut cancel = false;
        let mut save = false;
        let mut browse = false;
        let r = Modal::new(Id::new("export"))
            .frame(
                Frame::window(&c.style())
                    .inner_margin(22)
                    .corner_radius(16.),
            )
            .show(c, |ui| {
                if e.picker.is_some() {
                    ui.disable();
                }
                ui.set_width(524.);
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
                                        .with_extension(e.extension())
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
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), 56.),
                    Layout::left_to_right(Align::Max),
                    |ui| {
                        let width = ui.available_width() - 80. - ui.spacing().item_spacing.x;
                        let path = field(ui, width, "保存位置", &mut e.path);
                        if path.changed() {
                            e.error.clear();
                        }
                        path.on_hover_text(&e.path);
                        browse = ui
                            .add_sized([80., 36.], Button::new("选择…").corner_radius(8.))
                            .on_hover_text("选择保存目录和文件名")
                            .clicked();
                    },
                );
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
        if cancel || (r.should_close() && !picking) {
            return;
        }
        if browse {
            e.choose(c);
        }
        if save {
            let mongo = self.p.engine == MongoDB;
            let json = e.json;
            let result = (|| -> anyhow::Result<()> {
                let mut w = create(Path::new(&e.path)).map_err(|err| {
                    if err
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists)
                    {
                        anyhow::anyhow!("文件已存在，请更换文件名或保存位置。")
                    } else {
                        err
                    }
                })?;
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
const MAX_SUGGESTIONS: usize = 6;

fn table_rank(name: &str, input: &str) -> Option<u8> {
    if name.starts_with(input) {
        return Some(0);
    }
    if name.split('_').any(|part| part.starts_with(input)) {
        return Some(1);
    }
    if name.contains(input) {
        return Some(2);
    }
    // Each typed fragment starts a later segment, skipping intervening words.
    if !input.contains('_') {
        return None;
    }
    let mut parts = name.split('_');
    if input
        .split('_')
        .all(|s| !s.is_empty() && parts.any(|part| part.starts_with(s)))
    {
        return Some(3);
    }
    None
}

fn table_options(objects: &[(String, String)], schema: Option<&str>, input: &str) -> Vec<String> {
    let mut best = Vec::new();
    let mut add = |name: &str, rank: u8| {
        let score = (rank, name.len());
        let pos = best.partition_point(|(key, _)| *key <= score);
        if pos < MAX_SUGGESTIONS && !best.iter().any(|(_, s)| s == name) {
            best.insert(pos, (score, name.to_owned()));
            best.truncate(MAX_SUGGESTIONS);
        }
    };
    for (owner, name) in objects {
        if let Some(schema) = schema {
            if !owner.eq_ignore_ascii_case(schema) {
                continue;
            }
        } else {
            if owner == "information_schema" || owner.starts_with("pg_") {
                continue;
            }
            if !owner.is_empty()
                && owner.to_lowercase().starts_with(input)
                && !owner.eq_ignore_ascii_case(input)
            {
                add(owner, 1);
            }
        }
        let lower = name.to_lowercase();
        if lower != input
            && let Some(rank) = table_rank(&lower, input)
        {
            add(name, rank);
        }
    }
    best.into_iter().map(|(_, s)| s).collect()
}

#[cfg(test)]
fn suggest(s: &str, objects: &[(String, String)], cols: &[String]) -> Vec<String> {
    suggest_with(s, objects, |_, add| {
        for name in cols {
            add(name);
        }
    })
}

fn suggest_with(
    s: &str,
    objects: &[(String, String)],
    load: impl FnOnce(Option<&str>, &mut dyn FnMut(&str)),
) -> Vec<String> {
    let word = prefix(s);
    let Some(tokens) = editor::completion_tokens(s, word) else {
        return vec![];
    };
    let lower = word.to_lowercase();
    let (context, schema) = match tokens.as_slice() {
        [before @ .., owner, "."] => (before, Some(owner.trim_matches(['"', '`']))),
        _ => (tokens.as_slice(), None),
    };
    let prev = context.last().copied().unwrap_or("").to_ascii_uppercase();
    let clause = context
        .iter()
        .rev()
        .find_map(|s| {
            let key = s.to_ascii_uppercase();
            matches!(
                key.as_str(),
                "SELECT"
                    | "FROM"
                    | "WHERE"
                    | "HAVING"
                    | "ON"
                    | "SET"
                    | "ORDER"
                    | "GROUP"
                    | "JOIN"
                    | "VALUES"
                    | "LIMIT"
                    | "RETURNING"
            )
            .then_some(key)
        })
        .unwrap_or_default();
    if matches!(
        prev.as_str(),
        "FROM" | "JOIN" | "INTO" | "UPDATE" | "TABLE" | "DESCRIBE"
    ) || prev == "," && matches!(clause.as_str(), "FROM" | "JOIN")
    {
        return table_options(objects, schema, &lower);
    }
    let (columns, keywords) = match prev.as_str() {
        _ if schema.is_some() => (true, ""),
        "" => (
            false,
            "SELECT WITH INSERT UPDATE DELETE CREATE ALTER DROP SHOW DESCRIBE",
        ),
        "UNION" => (false, "ALL SELECT"),
        "ALL" => (false, "SELECT"),
        "INSERT" => (false, "INTO"),
        "DELETE" => (false, "FROM"),
        "CREATE" | "ALTER" | "DROP" => (false, "TABLE"),
        "ORDER" | "GROUP" => (false, "BY"),
        "LEFT" | "RIGHT" | "INNER" | "FULL" => (false, "JOIN"),
        "IS" => (false, "NOT NULL TRUE FALSE"),
        "NOT"
            if context
                .iter()
                .rev()
                .nth(1)
                .is_some_and(|s| s.eq_ignore_ascii_case("IS")) =>
        {
            (false, "NULL TRUE FALSE")
        }
        "NOT" => (true, "IN LIKE BETWEEN EXISTS"),
        "SELECT" | "DISTINCT" | "RETURNING" => (true, "DISTINCT COUNT SUM AVG MAX MIN CASE"),
        "WHERE" | "HAVING" | "ON" | "AND" | "OR" | "WHEN" => (true, "NOT EXISTS"),
        "(" => (true, "SELECT"),
        "BY" | "SET" | "," => (true, ""),
        "=" | "<" | ">" | "VALUES" => (true, "NULL TRUE FALSE"),
        _ => match clause.as_str() {
            "SELECT" => (false, "FROM AS"),
            "FROM" | "JOIN" => (
                false,
                "WHERE JOIN LEFT RIGHT INNER FULL ON AS ORDER GROUP LIMIT UNION",
            ),
            "WHERE" | "HAVING" | "ON" => (false, "AND OR IS NOT IN LIKE BETWEEN ORDER GROUP LIMIT"),
            "ORDER" | "GROUP" => (false, "ASC DESC HAVING ORDER LIMIT"),
            "LIMIT" => (false, "OFFSET"),
            _ => (false, "SET VALUES WHERE AS"),
        },
    };
    let mut list = vec![];
    let mut add = |candidate: &str| {
        if list.len() == MAX_SUGGESTIONS {
            return;
        }
        let name = candidate.to_lowercase();
        if name != lower && name.starts_with(&lower) && !list.iter().any(|s| s == candidate) {
            list.push(candidate.to_owned());
        }
    };
    if columns {
        load(schema, &mut add);
    }
    for name in keywords.split_whitespace() {
        add(name);
    }
    list
}
#[derive(Default)]
pub struct Complete {
    options: Vec<String>,
    cursor: text::CCursor,
    index: usize,
    accept: bool,
    waiting: bool,
}

impl Tab {
    pub fn complete_sql(
        &mut self,
        ui: &mut Ui,
        out: &mut text_edit::TextEditOutput,
        sessions: &sessions::Sessions,
        rt: &tokio::runtime::Runtime,
    ) {
        let session = sessions.open.get(&self.p.id).filter(|s| {
            !s.browsing && s.profile.db == self.p.db && s.profile.engine == self.p.engine
        });
        self.complete.show(ui, out, &mut self.sql, session, rt);
    }
}

impl Complete {
    pub fn active(&self) -> bool {
        self.waiting || !self.options.is_empty()
    }
    pub fn keys(&mut self, ui: &Ui) {
        if !self.active() {
            return;
        }
        let complete = Hotkey::Complete.binding(ui.ctx());
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                *self = Self::default();
            }
            if self.options.is_empty() {
                return;
            }
            if complete.consume(i) {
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
        session: Option<&sessions::Session>,
        rt: &tokio::runtime::Runtime,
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
        if !self.active() && !out.response.changed() {
            return;
        }
        let cursor = caret.ccursor.index;
        let end = sql.char_indices().nth(cursor).map_or(sql.len(), |(i, _)| i);
        let before = &sql[..end];
        let word = prefix(before);
        if out.response.changed() {
            *self = Self::default();
            if (word.is_empty() && !before.ends_with('.'))
                || word.starts_with(|c: char| c.is_ascii_digit())
                || sql.trim_start().starts_with("@query")
            {
                return;
            }
            self.cursor = caret.ccursor;
        } else if !self.accept
            && (self.cursor.index != cursor
                || (!out.response.has_focus() && !ui.input(|i| i.pointer.any_down())))
        {
            *self = Self::default();
            return;
        }
        if out.response.changed() || (self.waiting && !self.accept) {
            self.waiting = false;
            let objects = session.map_or(&[][..], |s| s.objects.as_slice());
            self.options = suggest_with(before, objects, |owner, add| {
                if let Some(session) = session {
                    self.waiting = session.completion_columns(
                        rt,
                        ui.ctx(),
                        sql::current(sql, cursor),
                        owner,
                        add,
                    );
                }
            });
            self.index = self.index.min(self.options.len().saturating_sub(1));
        }
        if self.options.is_empty() {
            return;
        }
        let mut at = out.galley_pos + out.galley.pos_from_cursor(&caret).left_bottom().to_vec2();
        let screen = ui.ctx().screen_rect();
        let font = TextStyle::Button.resolve(ui.style());
        let width = self
            .options
            .iter()
            .map(|s| {
                ui.painter()
                    .layout_no_wrap(s.clone(), font.clone(), Color32::WHITE)
                    .size()
                    .x
                    + 28.
            })
            .fold(160_f32, f32::max)
            .min(380.)
            .min((screen.width() - 28.).max(1.));
        at.x = at.x.min(screen.right() - width - 20.).max(screen.left());
        Area::new(out.response.id.with("complete"))
            .order(Order::Foreground)
            .fixed_pos(at)
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(width);
                    ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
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
    for (input, expected) in [
        ("sel", "SELECT"),
        (
            "select * from public.vpp_device",
            "select * from public.vpp_test_device",
        ),
        ("select * from 设备", "select * from 业务_设备表"),
    ] {
        let c = Context::default();
        let mut app = App::new(&c);
        let mut p = Postgres.new_profile();
        p.db = "app".into();
        let mut catalog = Grid::default();
        catalog.rows = ["vpp_test_device", "业务_设备表"]
            .into_iter()
            .map(|table| vec![Some("public".into()), Some(table.into())])
            .collect();
        app.accept_verified(p.clone(), catalog);
        let mut state = Complete::default();
        let mut sql = String::new();
        for events in [
            vec![],
            vec![Event::Text(input.into())],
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
                        state.show(
                            ui,
                            &mut out,
                            &mut sql,
                            app.sessions.open.get(&p.id),
                            &app.rt,
                        );
                    });
                },
            );
        }
        assert_eq!(sql, expected);
        assert!(!state.active());
    }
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
