use super::*;

#[derive(Default)]
pub(crate) struct Picker {
    pub open: bool,
    index: usize,
    filter: String,
    replace: Option<u64>,
}

impl Library {
    fn for_target<'a>(&'a self, p: &'a Profile) -> impl Iterator<Item = &'a Query> {
        self.items
            .iter()
            .filter(move |q| q.connection == p.id && q.engine == p.engine && q.database == p.db)
    }
    pub(crate) fn count_for(&self, p: &Profile) -> usize {
        self.for_target(p).count()
    }
}

impl Picker {
    pub fn button(&mut self, ui: &mut Ui, area: Rect, t: &Tab, count: usize) {
        let empty = t.sql.trim().is_empty();
        let size = vec2(if empty { 92. } else { 28. }, 26.);
        let rect = Rect::from_min_size(area.right_top() + vec2(-9. - size.x, 9.), size);
        let r = ui
            .interact(rect, ui.id().with("quick-favorites"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let hot = r.hovered() || self.open;
        let accent = brand::accent(ui);
        let muted = brand::muted(ui);
        if empty || hot {
            ui.painter().rect_filled(
                rect,
                8.,
                if hot {
                    accent.gamma_multiply(0.12)
                } else {
                    muted.gamma_multiply(0.075)
                },
            );
        }
        star(ui, rect.left_center() + vec2(14., 0.), true, hot);
        if empty {
            let color = if hot {
                accent
            } else {
                ui.visuals().text_color()
            };
            ui.painter().text(
                rect.left_center() + vec2(27., 0.),
                Align2::LEFT_CENTER,
                format!("收藏 {count}"),
                FontId::proportional(12.),
                color,
            );
            let m = rect.right_center() - vec2(12., 0.);
            ui.painter().line(
                vec![m - vec2(3.5, 1.5), m + vec2(0., 1.5), m + vec2(3.5, -1.5)],
                Stroke::new(1.4_f32, muted),
            );
        }
        let reason = if t.job.is_some() {
            "请等待查询完成"
        } else if t.edit.dirty() || t.edit.busy() {
            "请先处理结果区的修改"
        } else {
            if cfg!(target_os = "windows") {
                "选择本库收藏查询  Ctrl+P"
            } else {
                "选择本库收藏查询  ⌘P"
            }
        };
        let click = r.on_hover_text(reason).clicked();
        if !self.open
            && !t.edit.blocking()
            && (click || ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::P)))
        {
            if t.job.is_some() || t.edit.dirty() {
                return;
            }
            *self = Self {
                open: true,
                ..Default::default()
            };
            ui.ctx().request_repaint();
        }
    }

    pub fn show(&mut self, c: &Context, library: &Library, t: &mut Tab, serial: &mut u64) -> bool {
        let queries: Vec<_> = library.for_target(&t.p).collect();
        if queries.is_empty() || t.edit.blocking() || t.edit.dirty() || t.job.is_some() {
            self.open = false;
            return false;
        }
        let id = Id::new("quick-favorites-menu");
        let mut choice = None;
        let mut cancel = false;
        let mut confirm = false;
        let response = Modal::new(id)
            .area(Modal::default_area(id).anchor(Align2::RIGHT_TOP, vec2(-19., 52.)))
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
                if let Some(q) = queries.iter().find(|q| Some(q.id) == self.replace) {
                    ui.add_space(3.);
                    ui.label("替换当前未保存的输入？");
                    ui.add(Label::new(RichText::new(&q.name).color(brand::muted(ui))).truncate());
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("替换").clicked() {
                                choice = Some(*q);
                                confirm = true;
                            }
                            cancel = ui.button("取消").clicked();
                        });
                    });
                    return;
                }
                self.replace = None;
                let (step, enter) = ui.input_mut(|i| {
                    let step = if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                        -1
                    } else if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                        1
                    } else {
                        0
                    };
                    let ime = i.events.iter().any(|e| matches!(e, Event::Ime(_)));
                    (step, !ime && i.consume_key(Modifiers::NONE, Key::Enter))
                });
                if queries.len() > 6 || !self.filter.is_empty() {
                    let r = ui.add(
                        TextEdit::singleline(&mut self.filter)
                            .hint_text("搜索本库收藏")
                            .desired_width(f32::INFINITY)
                            .margin(7),
                    );
                    r.request_focus();
                    if r.changed() {
                        self.index = 0;
                    }
                }
                let needle = self.filter.trim().to_lowercase();
                let hits: Vec<_> = queries
                    .iter()
                    .copied()
                    .filter(|q| {
                        needle.is_empty()
                            || q.name.to_lowercase().contains(&needle)
                            || q.collection.to_lowercase().contains(&needle)
                    })
                    .collect();
                if hits.is_empty() {
                    ui.weak("没有匹配的收藏");
                    return;
                }
                self.index = self.index.saturating_add_signed(step).min(hits.len() - 1);
                if enter {
                    choice = Some(hits[self.index]);
                }
                let list_height = crate::quick::EDITOR.y - ui.cursor().top() - 20.;
                ScrollArea::vertical()
                    .max_height(list_height)
                    .show(ui, |ui| {
                        for (i, q) in hits.iter().enumerate() {
                            let (rect, r) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 32.),
                                Sense::click(),
                            );
                            if step != 0 && i == self.index {
                                r.scroll_to_me(None);
                            }
                            if r.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                                self.index = i;
                            }
                            let selected = i == self.index;
                            let color = if selected {
                                brand::accent(ui)
                            } else {
                                ui.visuals().text_color()
                            };
                            if selected {
                                ui.painter()
                                    .rect_filled(rect, 6., color.gamma_multiply(0.11));
                            }
                            star(ui, rect.left_center() + vec2(15., 0.), true, false);
                            let mut text = rect.shrink2(vec2(10., 0.));
                            text.min.x += 20.;
                            if !q.collection.is_empty() {
                                let (name, collection) =
                                    text.split_left_right_at_x(text.right() - 80.);
                                text = name;
                                workspace::caption(
                                    ui,
                                    collection.shrink2(vec2(5., 0.)),
                                    &q.collection,
                                    brand::muted(ui),
                                    12.,
                                );
                            }
                            workspace::caption(ui, text, &q.name, color, 13.);
                            if r.on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(&q.name)
                                .clicked()
                            {
                                choice = Some(*q);
                            }
                        }
                    });
            });
        if cancel || response.should_close() {
            self.open = false;
            return false;
        }
        let Some(q) = choice else { return false };
        let unchanged = queries
            .iter()
            .any(|v| v.sql == t.sql && v.collection == t.table);
        if !confirm && !unchanged && (!t.sql.trim().is_empty() || !t.table.trim().is_empty()) {
            self.replace = Some(q.id);
            c.request_repaint();
            return false;
        }
        // A quick query is an independent draft. Never bind it to the saved workbench tab.
        let (sql, collection) = (q.sql.clone(), q.collection.clone());
        *serial += 1;
        *t = Tab::new(
            t.p.clone(),
            "快捷查询".into(),
            sql,
            collection,
            None,
            *serial,
        );
        self.open = false;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Tab, Library) {
        let mut p = MongoDB.new_profile();
        p.db = "metrics".into();
        let t = Tab::new(p, "快捷查询".into(), String::new(), String::new(), None, 1);
        let mut lib = Library::default();
        for i in 1..=8 {
            let mut q = Query::capture(&t);
            q.id = i;
            q.name = format!("query {i}");
            q.collection = format!("meters{i}");
            q.sql = format!(r#"{{"id":{i}}}"#);
            lib.items.push(q);
        }
        (t, lib)
    }

    #[test]
    fn quick_favorites_are_scoped_to_the_exact_target() {
        let (t, lib) = fixture();
        assert_eq!(lib.count_for(&t.p), 8);
        let mut other = t.p.clone();
        other.db = "another".into();
        assert_eq!(lib.count_for(&other), 0);
        other = t.p.clone();
        other.engine = Postgres;
        assert_eq!(lib.count_for(&other), 0);
        other = t.p.clone();
        other.id = "another".into();
        assert_eq!(lib.count_for(&other), 0);
    }

    fn choose(picker: &mut Picker, t: &mut Tab, lib: &Library) {
        let c = Context::default();
        let mut serial = t.id;
        for pressed in [false, true] {
            let input = RawInput {
                events: vec![Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            };
            let _ = c.run(input, |c| {
                picker.show(c, lib, t, &mut serial);
            });
        }
    }

    #[test]
    fn choosing_only_loads_the_filtered_query() {
        let (mut t, lib) = fixture();
        t.status = "old result".into();
        let mut picker = Picker {
            open: true,
            filter: "METERS7".into(),
            ..Default::default()
        };
        choose(&mut picker, &mut t, &lib);
        assert_eq!(t.table, "meters7");
        assert_eq!(t.sql, r#"{"id":7}"#);
        assert!(t.status.is_empty() && t.job.is_none() && t.favorite.is_none());
        assert!(!picker.open);
    }

    #[test]
    fn selecting_a_favorite_does_not_overwrite_a_draft() {
        let (mut t, lib) = fixture();
        t.sql = "draft".into();
        let mut picker = Picker {
            open: true,
            ..Default::default()
        };
        choose(&mut picker, &mut t, &lib);
        assert_eq!(picker.replace, Some(1));
        assert_eq!(t.sql, "draft");
        assert!(picker.open && t.job.is_none());
    }
}
