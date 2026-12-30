use super::*;

#[derive(Default)]
pub(super) struct Picker {
    job: Option<Job>,
    names: Vec<String>,
    switching: Option<String>,
    error: Option<String>,
    filter: String,
}

impl Picker {
    pub fn cached(session: &sessions::Session) -> Self {
        Self {
            names: session
                .objects
                .iter()
                .map(|(_, name)| name.clone())
                .collect(),
            ..Default::default()
        }
    }

    pub fn load(rt: &tokio::runtime::Runtime, c: &Context, p: &Profile) -> Self {
        let job = start(
            rt,
            c,
            p.clone(),
            db::databases(p),
            String::new(),
            db::Request::Catalog,
        );
        Self {
            job: Some(job),
            ..Default::default()
        }
    }

    pub fn button(ui: &mut Ui, edit: Rect, t: &Tab, brand: &brand::Brand) -> bool {
        let label = database_label(&t.p);
        let width = ui
            .painter()
            .layout_no_wrap(label.into(), FontId::proportional(12.), Color32::WHITE)
            .size()
            .x;
        let rect = Rect::from_min_size(
            edit.left_bottom() + vec2(9., -35.),
            vec2((width + 51.).min(256.), 26.),
        );
        let r = ui.interact(rect, ui.id().with("quick-db"), Sense::click());
        let enabled = t.job.is_none() && !t.edit.blocking() && !t.edit.dirty();
        let color = if enabled && (r.hovered() || t.p.db.is_empty()) {
            brand::accent(ui)
        } else {
            brand::muted(ui)
        };
        ui.painter().rect_filled(
            rect,
            8.,
            color.gamma_multiply(if r.hovered() { 0.12 } else { 0.065 }),
        );
        brand.logo(t.p.engine, 16.).paint_at(
            ui,
            Rect::from_center_size(rect.left_center() + vec2(14., 0.), Vec2::splat(16.)),
        );
        let mut text = rect;
        text.min.x += 28.;
        text.max.x -= 20.;
        workspace::caption(ui, text, label, color, 12.);
        let m = rect.right_center() - vec2(12., 0.);
        ui.painter().line(
            vec![m - vec2(3.5, 1.5), m + vec2(0., 1.5), m + vec2(3.5, -1.5)],
            Stroke::new(1.4_f32, color),
        );
        if !enabled {
            r.on_hover_text(if t.job.is_some() {
                "请等待查询完成"
            } else {
                "请先处理结果区的修改"
            });
            return false;
        }
        r.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!("切换数据库 · {} / {label}", t.p.name))
            .clicked()
    }

    pub fn verified(&mut self) -> Option<(String, Grid)> {
        self.switching.as_ref()?;
        let (result, _) = poll(&mut self.job)?;
        let db = self.switching.take()?;
        match result {
            Ok(grid) => Some((db, grid)),
            Err(e) => {
                self.error = Some(e.to_string());
                None
            }
        }
    }

    pub fn show(&mut self, c: &Context, t: &Tab, rt: &tokio::runtime::Runtime) -> bool {
        if self.switching.is_none()
            && let Some((result, _)) = poll(&mut self.job)
        {
            match result {
                Ok(grid) => {
                    self.names = grid
                        .rows
                        .into_iter()
                        .filter_map(|row| row.into_iter().next().flatten())
                        .collect()
                }
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        let id = Id::new("quick-db-picker");
        let mut choice = None;
        let response = Modal::new(id)
            .area(Modal::default_area(id).anchor(
                Align2::LEFT_BOTTOM,
                vec2(19., EDITOR.y - 51. - c.screen_rect().height()),
            ))
            .backdrop_color(Color32::TRANSPARENT)
            .frame(
                Frame::popup(&c.style())
                    .corner_radius(11.)
                    .inner_margin(7)
                    .shadow(brand::shadow(c.style().visuals.dark_mode, 5, 20, 22)),
            )
            .show(c, |ui| {
                ui.set_width(246.);
                ui.spacing_mut().item_spacing.y = 3.;
                if self.job.is_some() {
                    ui.weak(if self.switching.is_some() {
                        "正在切换数据库…"
                    } else {
                        "正在加载数据库…"
                    });
                    return;
                }
                if let Some(error) = &self.error {
                    ui.label("无法加载数据库，重新打开可重试");
                    ui.add(Label::new(error).truncate()).on_hover_text(error);
                    return;
                }
                if self.names.is_empty() {
                    ui.weak("没有可见的数据库");
                    return;
                }
                let enter = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                let search = ui.add(
                    TextEdit::singleline(&mut self.filter)
                        .hint_text("搜索数据库")
                        .desired_width(f32::INFINITY)
                        .margin(7),
                );
                search.request_focus();
                let needle = self.filter.trim().to_lowercase();
                let hits: Vec<_> = self
                    .names
                    .iter()
                    .filter(|name| needle.is_empty() || name.to_lowercase().contains(&needle))
                    .collect();
                if hits.is_empty() {
                    ui.weak("没有匹配的数据库");
                    return;
                }
                if hits.len() == 1 && enter {
                    choice = Some(hits[0].clone());
                }
                ScrollArea::vertical().max_height(156.).show_rows(
                    ui,
                    30.,
                    hits.len(),
                    |ui, range| {
                        for i in range {
                            let name = hits[i];
                            let selected = name == &t.p.db;
                            let (rect, r) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 30.),
                                Sense::click(),
                            );
                            let color = if selected {
                                brand::accent(ui)
                            } else {
                                ui.visuals().text_color()
                            };
                            if selected || r.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    6.,
                                    brand::accent(ui).gamma_multiply(if selected {
                                        0.13
                                    } else {
                                        0.06
                                    }),
                                );
                            }
                            workspace::database_icon(ui, rect.left_center() + vec2(15., 0.));
                            let mut text = rect.shrink2(vec2(9., 0.));
                            text.min.x += 21.;
                            workspace::caption(ui, text, name, color, 13.);
                            if r.on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(name)
                                .clicked()
                            {
                                choice = Some(name.clone());
                            }
                        }
                    },
                );
            });
        if response.should_close() {
            return true;
        }
        if let Some(db) = choice {
            if db == t.p.db || db.is_empty() {
                return true;
            }
            let mut p = t.p.clone();
            p.db = db.clone();
            let (sql, request) = db::verification(&p);
            self.switching = Some(db);
            self.job = Some(start(rt, c, p, sql, String::new(), request));
            c.request_repaint();
        }
        false
    }
}

pub(super) fn select(t: &mut Tab, db: String) -> bool {
    if db.is_empty() || t.p.db == db || t.job.is_some() || t.edit.blocking() || t.edit.dirty() {
        return false;
    }
    t.clear_result();
    t.p.db = db;
    t.table.clear();
    t.favorite = None;
    t.source = None;
    true
}

#[test]
fn switch_keeps_text_but_detaches_previous_database_state() {
    let mut t = Tab::new(
        MongoDB.new_profile(),
        "quick".into(),
        "{}".into(),
        "users".into(),
        None,
        1,
    );
    t.p.db = "old".into();
    t.status = "1".into();
    t.grid.rows.push(vec![Some("old".into())]);
    select(&mut t, "old".into());
    assert_eq!(t.grid.rows.len(), 1);
    select(&mut t, "new".into());
    assert_eq!(t.p.db, "new");
    assert!(t.grid.rows.is_empty() && t.status.is_empty() && t.table.is_empty());
    assert_eq!(t.sql, "{}");
}
