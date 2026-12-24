use super::*;
use chrono::Local;
#[derive(Serialize, Deserialize)]
struct Entry {
    time: String,
    query: Query,
    closed: bool,
    #[serde(skip)]
    restored: bool,
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Section {
    History,
    Templates,
}

#[derive(Default)]
pub(crate) struct Activity {
    entries: Vec<Entry>,
    persist: bool,
    filter: String,
    pub open: Option<Section>,
    group: String,
    form: template::Form,
    history_error: String,
    group_error: String,
}
fn path() -> std::path::PathBuf {
    config::file().with_file_name("history.json")
}
impl Activity {
    pub fn has_history(&self) -> bool {
        !self.entries.is_empty()
    }

    pub fn history_button(&mut self, ui: &mut Ui) {
        if ui
            .button("历史")
            .on_hover_text(format!("查询历史 · {}", Hotkey::History.label(ui.ctx())))
            .clicked()
        {
            self.open = Some(Section::History);
        }
    }

    pub fn load() -> Self {
        let mut state = Self::default();
        match fs::read(path()) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(entries) => {
                    state.entries = entries;
                    state.entries.truncate(100);
                    for e in &mut state.entries {
                        e.query.id = 0;
                    }
                    state.persist = true;
                }
                Err(_) => state.history_error = "历史文件格式错误，已暂停持久化".into(),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => state.history_error = e.to_string(),
        }
        state
    }
    fn save(&mut self) {
        if self.persist
            && let Err(e) = serde_json::to_vec(&self.entries)
                .map_err(anyhow::Error::from)
                .and_then(|data| {
                    let file = path();
                    config::private_dir(file.parent().unwrap())?;
                    config::atomic_write(&file, &data)
                })
        {
            self.history_error = e.to_string();
        }
    }
    pub fn remember(&mut self, t: &Tab, sql: String, closed: bool) {
        self.insert(t, sql, closed);
        self.save();
    }
    pub fn close_many<'a>(&mut self, tabs: impl Iterator<Item = &'a Tab>) {
        for t in tabs {
            self.insert(t, t.sql.clone(), true);
        }
        self.save();
    }
    fn insert(&mut self, t: &Tab, sql: String, closed: bool) {
        if sql.trim().is_empty() || sql.len() > 65536 {
            return;
        }
        let mut query = Query::capture(t);
        query.id = 0;
        query.sql = sql;
        self.entries
            .retain(|e| e.query != query || e.closed != closed);
        self.entries.insert(
            0,
            Entry {
                query,
                closed,
                restored: false,
                time: Local::now().format("%m-%d %H:%M").to_string(),
            },
        );
        self.entries.truncate(100);
    }
    pub fn collect(&mut self, t: &mut Tab) {
        if let Some(sql) = t.record.take() {
            self.remember(t, sql, false);
        }
    }
}
impl Entry {
    fn row(&self, ui: &mut Ui, list: &[Profile], brand: &brand::Brand) -> Response {
        let q = &self.query;
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 54.), Sense::click());
        let muted = brand::muted(ui);
        let accent = brand::accent(ui);
        let painter = ui.painter();
        if response.hovered() || response.has_focus() {
            painter.rect_filled(rect, 8., accent.gamma_multiply(0.09));
        } else {
            painter.hline(
                rect.x_range(),
                rect.bottom(),
                Stroke::new(1_f32, muted.gamma_multiply(0.12)),
            );
        }
        brand.logo(q.engine, 24.).paint_at(
            ui,
            Rect::from_center_size(rect.left_center() + vec2(21., 0.), Vec2::splat(24.)),
        );
        let owner = q.profile(list).map_or("原连接不可用", |p| p.name.as_str());
        let source = [owner, &q.database, &q.collection]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("  /  ");
        let preview = q.sql.trim_start().lines().next().unwrap_or("");
        let width = rect.width() - 44. - 104.;
        for (line, y, size, color) in [
            (preview, -10., 14., ui.visuals().text_color()),
            (source.as_str(), 11., 12., muted),
        ] {
            let mut job = text::LayoutJob::simple_singleline(
                line.to_owned(),
                FontId::proportional(size),
                color,
            );
            job.wrap = text::TextWrapping::truncate_at_width(width);
            let galley = painter.layout_job(job);
            let pos = rect.left_center() + vec2(44., y - galley.size().y * 0.5);
            painter.galley(pos, galley, color);
        }
        let right = rect.right_center() - vec2(10., 0.);
        painter.text(
            right - vec2(0., 10.),
            Align2::RIGHT_CENTER,
            &self.time,
            FontId::proportional(12.),
            muted,
        );
        let (status, color) = if self.closed {
            ("已关闭", muted)
        } else {
            ("已执行", accent)
        };
        painter.text(
            right + vec2(0., 11.),
            Align2::RIGHT_CENTER,
            status,
            FontId::proportional(12.),
            color,
        );
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(&q.sql)
    }
}

impl Activity {
    fn history_panel(
        &mut self,
        ui: &mut Ui,
        list: &[Profile],
        brand: &brand::Brand,
        restore: &mut Option<Query>,
    ) {
        let search = workspace::search_field(ui, &mut self.filter, "搜索语句、连接、数据库或集合");
        let needle = self.filter.trim().to_lowercase();
        let hits: Vec<_> = self
            .entries
            .iter()
            .filter(|e| {
                e.query.matches(list, &needle) || e.query.sql.to_lowercase().contains(&needle)
            })
            .collect();
        let muted = brand::muted(ui);
        if self.has_history() {
            ui.horizontal(|ui| {
                let hint = if needle.is_empty() {
                    "点击记录，在新标签中恢复".to_owned()
                } else {
                    format!("匹配 {} 条", hits.len())
                };
                ui.label(RichText::new(hint).size(12.).color(muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.filter.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "{}  重新打开最近关闭的查询",
                                Hotkey::Reopen.label(ui.ctx())
                            ))
                            .size(12.)
                            .color(muted),
                        );
                    } else if ui.link("清除搜索").clicked() {
                        self.filter.clear();
                        search.request_focus();
                    }
                });
            });
        }
        let height = if self.has_history() { 278. } else { 164. };
        if hits.is_empty() {
            let (title, hint) = if self.has_history() {
                ("没有匹配的记录", "试试其他关键词，或清除搜索查看全部记录。")
            } else {
                (
                    "暂无查询历史",
                    "执行查询或关闭查询标签后，可以在这里恢复语句。",
                )
            };
            ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
                ui.set_height(height);
                workspace::empty(ui, title, hint);
            });
        } else {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                let mut scroll = ScrollArea::vertical()
                    .id_salt("records")
                    .auto_shrink([false, false])
                    .max_height(height);
                if search.changed() {
                    scroll = scroll.vertical_scroll_offset(0.);
                }
                scroll.show_rows(ui, 54., hits.len(), |ui, range| {
                    for i in range {
                        let e = hits[i];
                        if e.row(ui, list, brand).clicked() {
                            *restore = Some(e.query.clone());
                        }
                    }
                });
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .checkbox(&mut self.persist, "重启后保留")
                .on_hover_text("保存最近 100 条原文，可能含敏感值。取消会移除历史文件。")
                .changed()
            {
                if self.persist {
                    self.save();
                } else if let Err(e) = fs::remove_file(path()) {
                    self.history_error = e.to_string();
                    self.persist = true;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let color = if !self.has_history() {
                    muted
                } else if ui.visuals().dark_mode {
                    Color32::from_rgb(255, 157, 158)
                } else {
                    Color32::from_rgb(178, 54, 62)
                };
                let clear = Button::new(RichText::new("清空历史").color(color)).frame(false);
                if ui
                    .add_enabled(self.has_history(), clear)
                    .on_hover_text("清空全部记录，包括未匹配的历史")
                    .clicked()
                {
                    self.entries.clear();
                    self.filter.clear();
                    self.save();
                }
            });
        });
    }
    fn group_panel(
        &mut self,
        ui: &mut Ui,
        list: &[Profile],
        lib: &Library,
        ready: bool,
        create: &mut bool,
        run: &mut bool,
    ) {
        let muted = brand::muted(ui);
        let accent = brand::accent(ui);
        let mut groups = std::collections::BTreeMap::<&str, Vec<&Query>>::new();
        for q in &lib.items {
            if !q.group.is_empty() {
                groups.entry(&q.group).or_default().push(q);
            }
        }
        let hint = format!(
            "在 filter 中用 {{{{参数名}}}} 标记变量，按 {} 收藏。",
            Hotkey::Save.label(ui.ctx())
        );
        ui.add_space(6.);
        if groups.is_empty() {
            ui.strong("暂无查询组");
            ui.label(RichText::new("收藏多个模板时填写相同的组名，即可一起查询。").color(muted));
            ui.label(RichText::new(hint).color(muted).size(13.));
            ui.add_space(8.);
            ui.separator();
            ui.horizontal(|ui| {
                if !ready {
                    ui.colored_label(muted, "请先连接并选择数据库");
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    *create = ui
                        .add_enabled_ui(ready, |ui| primary(ui, "新建参数模板"))
                        .inner
                        .clicked();
                });
            });
            return;
        }
        // Keep the action row stationary as the selection and parameter count change.
        let height = 260.;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.;
            ui.allocate_ui_with_layout(vec2(184., height), Layout::top_down(Align::Min), |ui| {
                Frame::new()
                    .fill(ui.visuals().faint_bg_color)
                    .corner_radius(10.)
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.set_width(164.);
                        ui.set_height(height - 20.);
                        ui.label(RichText::new("查询组").size(13.).color(muted));
                        ScrollArea::vertical()
                            .id_salt("groups")
                            .max_height(height - 90.)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                for (&name, entries) in &groups {
                                    let selected = self.group == name;
                                    let text = RichText::new(name).color(if selected {
                                        accent
                                    } else {
                                        ui.visuals().text_color()
                                    });
                                    let button = Button::new(text)
                                        .truncate()
                                        .selected(selected)
                                        .corner_radius(7.);
                                    let r = ui
                                        .add_sized([ui.available_width(), 34.], button)
                                        .on_hover_text(name);
                                    if r.clicked() && !selected {
                                        self.group = name.to_owned();
                                        self.form = Default::default();
                                        self.group_error.clear();
                                        for q in entries {
                                            if let Err(e) = self.form.add(&q.sql) {
                                                self.group_error = e.to_string();
                                            }
                                        }
                                    }
                                }
                            });
                        ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                            *create = ui
                                .add_enabled(
                                    ready,
                                    Button::new(RichText::new("＋ 新建参数模板").color(accent))
                                        .frame(false),
                                )
                                .on_hover_text(hint)
                                .on_disabled_hover_text("请先连接并选择数据库")
                                .clicked();
                        });
                    });
            });
            let size = vec2(ui.available_width(), height);
            ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                ui.set_min_size(size);
                let Some(targets) = groups.get(self.group.as_str()) else {
                    workspace::empty(ui, "选择查询组", "从左侧选择一组，核对目标并填写参数。");
                    return;
                };
                ui.strong(format!("查询目标 · {}", targets.len()));
                ScrollArea::vertical()
                    .id_salt(("targets", &self.group))
                    .max_height(100.)
                    .show(ui, |ui| {
                        for q in targets {
                            let owner = q.profile(list).map_or("已移除", |p| p.name.as_str());
                            let source = format!("{owner} / {}", q.database);
                            ui.horizontal(|ui| {
                                let w = (ui.available_width() - ui.spacing().item_spacing.x) * 0.4;
                                ui.allocate_ui_with_layout(
                                    vec2(w, 22.),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.set_min_width(w);
                                        ui.add(Label::new(&q.name).truncate())
                                            .on_hover_text(&q.name);
                                    },
                                );
                                ui.add(
                                    Label::new(RichText::new(&source).size(13.).color(muted))
                                        .truncate(),
                                )
                                .on_hover_text(source);
                            });
                        }
                    });
                ui.separator();
                ui.push_id(&self.group, |ui| self.form.fields(ui, 86.));
            });
        });
        if !self.group_error.is_empty() {
            ui.add(
                Label::new(RichText::new(&self.group_error).color(ui.visuals().error_fg_color))
                    .truncate(),
            )
            .on_hover_text(&self.group_error);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label("每个查询在独立标签中打开");
                ui.label(
                    RichText::new("切换标签会同步当前库及已开启的 MCP 共享。")
                        .size(12.)
                        .color(muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                *run = ui
                    .add_enabled_ui(groups.contains_key(self.group.as_str()), |ui| {
                        primary(ui, "执行整组")
                    })
                    .inner
                    .clicked();
            });
        });
    }
}
impl App {
    pub fn history_keys(&mut self, c: &Context) -> bool {
        if self.activity.open.is_some() {
            return true;
        }
        if Hotkey::History.consume(c) {
            self.activity.open = Some(Section::History);
            return true;
        }
        if Hotkey::Reopen.consume(c) {
            if let Some(index) = self
                .activity
                .entries
                .iter()
                .position(|e| e.closed && !e.restored)
            {
                let entry = &mut self.activity.entries[index];
                entry.restored = true;
                let q = entry.query.clone();
                self.open_favorite(c, q);
            }
            return true;
        }
        false
    }
    pub fn activity_dialog(&mut self, c: &Context) {
        let Some(section) = self.activity.open else {
            return;
        };
        let mut restore = None;
        let mut close = false;
        let mut run = false;
        let mut create = false;
        let a = &mut self.activity;
        let history = section == Section::History;
        let modal = Modal::new(Id::new("activity")).frame(
            Frame::window(&c.style())
                .inner_margin(20)
                .corner_radius(14.),
        );
        let response = modal.show(c, |ui| {
            let grouped = self.favorites.items.iter().any(|q| !q.group.is_empty());
            ui.set_width(if history {
                548.
            } else if grouped {
                568.
            } else {
                436.
            });
            if !history {
                ui.spacing_mut().item_spacing.y = 7.;
            }
            ui.horizontal(|ui| {
                ui.heading(match section {
                    Section::History => "查询历史",
                    Section::Templates => "参数模板与联合查询",
                });
                if history {
                    ui.label(
                        RichText::new(format!("{} 条", a.entries.len()))
                            .size(13.)
                            .color(brand::muted(ui)),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui.button("关闭").clicked();
                });
            });
            if history {
                ui.add_space(4.);
            } else {
                ui.separator();
            }
            match section {
                Section::History => a.history_panel(ui, &self.list, &self.brand, &mut restore),
                Section::Templates => a.group_panel(
                    ui,
                    &self.list,
                    &self.favorites,
                    self.active.as_ref().is_some_and(|p| !p.db.is_empty()),
                    &mut create,
                    &mut run,
                ),
            }
            if history && !a.history_error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &a.history_error);
            }
        });
        if run {
            match self.run_group(c) {
                Ok(()) => close = true,
                Err(e) => self.activity.group_error = e.to_string(),
            }
        }
        if create && let Some(p) = self.active.clone() {
            let source = self
                .tabs
                .get(self.idx)
                .filter(|t| t.p.id == p.id && t.p.db == p.db)
                .and_then(|t| t.source.clone());
            let (schema, table) = source.unwrap_or_else(|| (String::new(), "devices".to_string()));
            self.open(p.clone(), None);
            let t = &mut self.tabs[self.idx];
            if p.engine == MongoDB {
                t.table = table.clone();
            }
            let mut spec =
                serde_json::json!({"table":table,"filter":{"device_id":"{{id}}"},"limit":30});
            if p.engine == Postgres && !schema.is_empty() {
                spec["schema"] = schema.into();
            }
            t.sql = format!("@query\n{}", serde_json::to_string_pretty(&spec).unwrap());
            close = true;
        }
        if let Some(q) = restore {
            self.open_favorite(c, q);
            close = true;
        }
        if close || response.should_close() {
            self.activity.open = None;
            self.activity.form = Default::default();
            self.activity.group.clear();
            self.activity.group_error.clear();
        }
    }
    fn prepare_group(&self) -> Result<Vec<(Profile, Query, String, String)>> {
        let mut jobs = Vec::new();
        for q in self
            .favorites
            .items
            .iter()
            .filter(|q| !q.group.is_empty() && q.group == self.activity.group)
        {
            let session = self
                .sessions
                .open
                .get(&q.connection)
                .filter(|s| s.profile.engine == q.engine && !s.browsing)
                .ok_or_else(|| anyhow::anyhow!("请先连接「{}」的数据库", q.name))?;
            let mut p = session.profile.clone();
            p.db = q.database.clone();
            let (sql, table) = template::compile(&p, &q.sql, &self.activity.form.args(&q.sql)?)?;
            jobs.push((p, q.clone(), sql, table));
        }
        ensure!((1..=8).contains(&jobs.len()), "每组支持 1 到 8 个模板");
        Ok(jobs)
    }
    fn run_group(&mut self, c: &Context) -> Result<()> {
        for (p, q, sql, table) in self.prepare_group()? {
            self.serial += 1;
            let mut t = Tab::new(p, q.name, q.sql, table.clone(), None, self.serial);
            t.launch_template(&self.rt, c, sql, table);
            self.idx = self.tabs.len();
            self.tabs.push(t);
        }
        self.catalog_open = false;
        self.follow_tab(c);
        Ok(())
    }
}

#[test]
fn bounded_restore_without_execution_or_credentials() {
    let ctx = Context::default();
    let mut app = App::new(&ctx);
    app.activity = Activity::default();
    let mut p = Postgres.new_profile();
    p.db = "history".into();
    p.password = "secret".into();
    app.list.push(p.clone());
    app.accept_verified(p.clone(), Grid::default());
    app.open(p, None);
    let t = &mut app.tabs[0];
    t.grid.rows.push(vec![Some("result-secret".into())]);
    t.favorite = Some(12);
    for i in 0..105 {
        app.activity.remember(t, format!("select {i}"), false);
    }
    t.sql = "select 42".into();
    app.close_tabs(workspace::CloseTabs::One(0));
    assert_eq!(app.activity.entries.len(), 100);
    assert!(
        !serde_json::to_string(&app.activity.entries)
            .unwrap()
            .contains("secret")
    );
    let q = app.activity.entries[0].query.clone();
    app.open_favorite(&ctx, q);
    let t = &app.tabs[0];
    assert_eq!(t.sql, "select 42");
    assert!(t.favorite.is_none() && t.job.is_none() && t.grid.rows.is_empty());
}
#[test]
fn group_validates_all_members_before_starting() {
    let c = Context::default();
    let mut app = App::new(&c);
    app.favorites.items.clear();
    app.activity.group = "test".into();
    for engine in [Postgres, MongoDB] {
        let mut p = engine.new_profile();
        p.db = "app".into();
        app.list.push(p.clone());
        if engine == Postgres {
            app.accept_verified(p.clone(), Grid::default());
        }
        let t = Tab::new(
            p,
            "test".into(),
            r#"@query {"table":"events"}"#.into(),
            "events".into(),
            None,
            0,
        );
        let mut q = Query::capture(&t);
        q.group = "test".into();
        app.favorites.items.push(q);
    }
    assert!(app.run_group(&c).is_err());
    assert!(app.tabs.is_empty());
}

#[test]
fn panels_render_at_minimum_window_size() {
    let c = Context::default();
    let mut app = App::new(&c);
    let mut p = Postgres.new_profile();
    p.db = "app".into();
    app.list.push(p.clone());
    app.accept_verified(p.clone(), Grid::default());
    let t = Tab::new(
        p,
        "test".into(),
        r#"@query {"table":"events","filter":{"id":"{{id}}"}}"#.into(),
        String::new(),
        None,
        1,
    );
    let mut q = Query::capture(&t);
    q.group = "test".into();
    app.favorites.items = vec![q];
    app.activity = Activity::default();
    app.activity.remember(&t, "select 1".into(), false);
    for (section, panel) in [Section::History, Section::Templates]
        .into_iter()
        .enumerate()
    {
        app.activity.open = Some(panel);
        app.activity.group = "test".into();
        for frame in 0..2 {
            let out = c.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 600.))),
                    ..Default::default()
                },
                |c| app.activity_dialog(c),
            );
            assert!(!out.shapes.is_empty());
            if frame == 1 {
                let labels: Vec<_> = out
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::Text(t) => Some(t.galley.text()),
                        _ => None,
                    })
                    .collect();
                assert!(!labels.contains(&"时间转换"));
                for (index, title) in ["查询历史", "参数模板与联合查询"].iter().enumerate()
                {
                    assert_eq!(labels.contains(title), section == index, "{title}");
                }
            }
        }
    }
}

#[test]
fn group_prepares_distinct_databases_on_one_connection_without_switching() {
    let c = Context::default();
    let mut app = App::new(&c);
    app.favorites.items.clear();
    app.activity.group = "test".into();
    let mut p = Postgres.new_profile();
    p.db = "active".into();
    app.list.push(p.clone());
    app.accept_verified(p.clone(), Grid::default());
    for database in ["first", "second"] {
        p.db = database.into();
        let t = Tab::new(
            p.clone(),
            database.into(),
            r#"@query {"table":"events","limit":1}"#.into(),
            String::new(),
            None,
            0,
        );
        let mut q = Query::capture(&t);
        q.group = "test".into();
        app.favorites.items.push(q);
    }
    let jobs = app.prepare_group().unwrap();
    assert_eq!(
        jobs.iter().map(|j| j.0.db.as_str()).collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert!(jobs.iter().all(|j| j.2.ends_with("LIMIT 1")));
    assert_eq!(app.sessions.open[&p.id].profile.db, "active");
}

#[test]
fn editor_and_empty_favorites_open_their_own_panels() {
    for engine in [Postgres, MongoDB] {
        let c = Context::default();
        let mut app = App::new(&c);
        app.favorites.items.clear();
        let mut p = engine.new_profile();
        p.db = "app".into();
        app.list = vec![p.clone()];
        app.accept_verified(p.clone(), Grid::default());
        app.open(p, None);
        let frame = |app: &mut App, events| {
            c.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 600.))),
                    events,
                    ..Default::default()
                },
                |c| {
                    SidePanel::left("connections")
                        .exact_width(278.)
                        .frame(Frame::NONE.inner_margin(14))
                        .show(c, |ui| app.side(ui));
                    CentralPanel::default().show(c, |ui| app.center(ui));
                },
            )
        };
        frame(&mut app, vec![]);
        for (label, expected) in [("模板", Section::Templates), ("历史", Section::History)] {
            let output = frame(&mut app, vec![]);
            let mut point = None;
            for shape in output.shapes {
                if let Shape::Text(t) = shape.shape {
                    let pos = t.pos + t.galley.size() * 0.5;
                    assert_ne!(t.galley.text(), "工具");
                    if t.galley.text() == label {
                        point = Some(pos);
                    }
                }
            }
            let pos = point.expect(label);
            let event = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(&mut app, vec![Event::PointerMoved(pos), event(true)]);
            frame(&mut app, vec![event(false)]);
            assert!(app.activity.open == Some(expected), "{label}");
            app.activity.open = None;
        }
    }
}

#[test]
fn history_distinguishes_empty_filtered_and_matching_queries() {
    let c = Context::default();
    let mut app = App::new(&c);
    app.activity = Activity {
        open: Some(Section::History),
        ..Default::default()
    };
    let render = |app: &mut App| {
        let mut labels = Vec::new();
        for _ in 0..3 {
            let out = c.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 600.))),
                    ..Default::default()
                },
                |c| app.activity_dialog(c),
            );
            labels = out
                .shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
        }
        labels
    };
    assert!(render(&mut app).iter().any(|s| s == "暂无查询历史"));
    let mut p = Postgres.new_profile();
    p.name = "开发环境".into();
    p.db = "analytics".into();
    app.list = vec![p.clone()];
    let tab = Tab::new(p, "test".into(), String::new(), String::new(), None, 1);
    app.activity
        .insert(&tab, "\nSELECT 42\nFROM devices".into(), true);
    app.activity.filter = "unmatched".into();
    assert!(render(&mut app).iter().any(|s| s == "没有匹配的记录"));
    app.activity.filter = "DEVICES".into();
    let labels = render(&mut app);
    for label in [
        "SELECT 42",
        "已关闭",
        "开发环境",
        "analytics",
        "重启后保留",
        "清空历史",
    ] {
        assert!(labels.iter().any(|s| s.contains(label)), "{label}");
    }
    assert_eq!(app.activity.entries.len(), 1);
}

#[test]
fn template_group_selection_is_explicit_and_preserves_the_footer() {
    let c = Context::default();
    let mut app = App::new(&c);
    app.activity = Activity {
        open: Some(Section::Templates),
        ..Default::default()
    };
    app.favorites.items.clear();
    let draw = |app: &mut App, events| {
        c.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 600.))),
                events,
                ..Default::default()
            },
            |c| app.activity_dialog(c),
        )
        .shapes
        .into_iter()
        .filter_map(|s| {
            if let Shape::Text(t) = s.shape {
                Some((
                    t.galley.text().to_owned(),
                    t.visual_bounding_rect().center(),
                ))
            } else {
                None
            }
        })
        .collect::<std::collections::HashMap<_, _>>()
    };
    draw(&mut app, vec![]);
    let empty = draw(&mut app, vec![]);
    assert!(empty.contains_key("新建参数模板") && empty.contains_key("暂无查询组"));
    let mut p = Postgres.new_profile();
    p.db = "app".into();
    app.list = vec![p.clone()];
    for i in 0..8 {
        let t = Tab::new(
            p.clone(),
            format!("设备 {i}"),
            r#"@query {"table":"devices","filter":{"id":"{{id}}"}}"#.into(),
            String::new(),
            None,
            i,
        );
        let mut q = Query::capture(&t);
        q.group = "设备排查".into();
        app.favorites.items.push(q);
    }
    for _ in 0..3 {
        draw(&mut app, vec![]);
    }
    let before = draw(&mut app, vec![]);
    assert!(app.activity.group.is_empty());
    let pos = before["设备排查"];
    assert!(pos.y > before["查询组"].y && pos.y < before["＋ 新建参数模板"].y);
    for pressed in [true, false] {
        draw(
            &mut app,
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
    draw(&mut app, vec![]);
    let after = draw(&mut app, vec![]);
    assert_eq!(app.activity.group, "设备排查");
    assert!(after.contains_key("id") && after.contains_key("查询目标 · 8"));
    assert!(before["执行整组"].distance(after["执行整组"]) < 2.);
    assert!(after["执行整组"].y < 580.);
    assert!(app.tabs.is_empty());
}
