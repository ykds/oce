use super::*;

impl App {
    // A separate layer keeps editor geometry, result columns and scroll offsets stable.
    pub(super) fn catalog_drawer(&mut self, c: &Context, selected_online: bool) {
        let Some(p) = self
            .active
            .as_ref()
            .filter(|p| self.sessions.open.contains_key(&p.id))
        else {
            return;
        };
        if selected_online {
            self.catalog_open = true;
        }
        if !self.catalog_open {
            Area::new(Id::new("catalog-toggle"))
                .order(Order::Middle)
                .anchor(Align2::RIGHT_TOP, vec2(-12., 16.))
                .fade_in(false)
                .show(c, |ui| {
                    if ui.button("对象浏览器").clicked() {
                        self.catalog_open = true;
                    }
                });
            return;
        }
        let p = p.clone();
        let bounds = c.screen_rect().shrink(12.);
        let width = (c.screen_rect().width() * 0.28).clamp(288., 392.);
        let size = vec2(width, bounds.height());
        let drawer = Area::new(Id::new("catalog-drawer"))
            .order(Order::Middle)
            .fixed_pos(bounds.right_top() - vec2(width, 0.))
            .default_size(size)
            .fade_in(false)
            .show(c, |ui| {
                let dark = ui.visuals().dark_mode;
                let frame = Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .shadow(brand::shadow(dark, 3, 18, 16))
                    .corner_radius(14.)
                    .stroke(ui.visuals().window_stroke)
                    .inner_margin(14);
                let content_size = size - frame.total_margin().sum();
                frame.show(ui, |ui| {
                    ui.set_min_size(content_size);
                    ui.set_max_size(content_size);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("对象浏览器").strong().size(16.));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("收起").clicked() {
                                self.catalog_open = false;
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.add(self.brand.logo(p.engine, 16.));
                        ui.add(
                            Label::new(RichText::new(&p.name).color(brand::muted(ui)).size(13.))
                                .truncate(),
                        );
                    });
                    ui.add_space(4.);
                    ui.separator();
                    self.catalog_contents(ui, p);
                });
            });
        // A click on an online connection belongs to the drawer even though the row is outside it.
        if !selected_online && drawer.response.clicked_elsewhere() {
            self.catalog_open = false;
            c.request_repaint();
        }
    }

    fn catalog_contents(&mut self, ui: &mut Ui, p: Profile) {
        let c = ui.ctx().clone();
        let Some(session) = self.sessions.open.get(&p.id) else {
            return;
        };
        let browsing = session.browsing;
        let pending = self.sessions.refreshing(&p.id);
        let same_db = session.profile.db == p.db;
        let (switch, reload) = workspace::tools(ui, &p.db, browsing, pending);
        if reload && pending {
            self.sessions.cancel_catalog(&p.id);
        } else if !pending {
            if (switch && !browsing) || (reload && browsing) {
                self.browse_databases(&c, &p);
            } else if reload || switch {
                self.connect(&c, p.clone())
            }
        }
        // A tab can switch targets before its directory arrives. Never use another database's rows.
        if !same_db {
            if pending {
                ui.weak("正在加载目录…");
            } else {
                ui.weak("点击刷新加载当前数据库");
            }
            return;
        }
        let session = &self.sessions.open[&p.id];
        if p.engine == TDengine
            && !pending
            && let Some(error) = self.sessions.catalog_error(&p.id)
        {
            ui.colored_label(ui.visuals().error_fg_color, "目录加载失败，可刷新重试")
                .on_hover_text(error);
        }
        if !session.catalog_ready {
            if pending {
                ui.weak(if browsing {
                    "正在加载数据库…"
                } else {
                    "正在加载目录，可先执行 SQL"
                });
            } else if self.sessions.catalog_error(&p.id).is_none() {
                ui.weak("点击刷新加载目录");
            }
            return;
        }
        if let Some(page) = session.next_catalog {
            let label = if page == db::TdPage::Tables(0) {
                "加载普通表和子表"
            } else {
                "加载更多"
            };
            if session.objects.is_empty() {
                ui.weak("当前库没有可见的超级表");
                if ui.add_enabled(!pending, Button::new(label)).clicked() {
                    self.more_tables(&c, &p.id);
                }
                return;
            }
            workspace::search_field(ui, &mut self.filter, "搜索已加载的对象");
            ui.horizontal(|ui| {
                ui.weak(format!(
                    "已加载 {} 项",
                    self.sessions.open[&p.id].objects.len()
                ));
                if ui
                    .add_enabled(!self.sessions.refreshing(&p.id), Button::new(label))
                    .clicked()
                {
                    self.more_tables(&c, &p.id);
                }
            });
        } else {
            workspace::search(ui, &mut self.filter, browsing);
        }
        let needle = self.filter.to_lowercase();
        let grouped = p.engine == Postgres && !browsing;
        let session = self.sessions.open.get_mut(&p.id).unwrap();
        if grouped {
            session.tree.controls(ui);
            session.tree.update(&session.objects, &needle);
        }
        let filtered = (!grouped && !needle.is_empty()).then(|| {
            session
                .objects
                .iter()
                .enumerate()
                .filter_map(|(i, (s, t))| {
                    format!("{s}.{t}")
                        .to_lowercase()
                        .contains(&needle)
                        .then_some(i)
                })
                .collect::<Vec<_>>()
        });
        let count = if grouped {
            session.tree.rows.len()
        } else {
            filtered.as_ref().map_or(session.objects.len(), Vec::len)
        };
        if count == 0 {
            ui.add_space(12.);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(if !needle.is_empty() {
                        "没有匹配项"
                    } else if browsing {
                        "没有可见的数据库"
                    } else if p.engine == MongoDB {
                        "当前库没有可见的集合"
                    } else {
                        "当前库没有可见的表"
                    })
                    .size(13.)
                    .color(brand::muted(ui)),
                );
                if !needle.is_empty() {
                    if ui.link("清空搜索").clicked() {
                        self.filter.clear()
                    }
                } else if !browsing && ui.link("切换数据库").clicked() {
                    self.browse_databases(&c, &p);
                }
            });
            return;
        }
        ScrollArea::vertical()
            .id_salt((&p.id, &p.db, browsing, &needle))
            .show_rows(ui, 24., count, |ui, range| {
                for i in range {
                    let index = if grouped {
                        let session = self.sessions.open.get_mut(&p.id).unwrap();
                        match session.tree.rows[i] {
                            schema::Row::Header { first, count, open } => {
                                session.tree.header(
                                    ui,
                                    &session.objects[first].0,
                                    count,
                                    open,
                                    !needle.is_empty(),
                                );
                                continue;
                            }
                            schema::Row::Table(index) => index,
                        }
                    } else {
                        filtered.as_ref().map_or(i, |ids| ids[i])
                    };
                    let item = self.sessions.open[&p.id].objects[index].clone();
                    let (s, t) = &item;
                    let label = if grouped || s.is_empty() {
                        t.clone()
                    } else {
                        format!("{s}.{t}")
                    };
                    let (mut rect, response) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 24.), Sense::click());
                    if grouped {
                        ui.painter().vline(
                            rect.left() + 12.,
                            rect.top() - 4.0..=rect.bottom() + 4.,
                            Stroke::new(1_f32, brand::muted(ui).gamma_multiply(0.19)),
                        );
                        rect.min.x += 22.;
                    }
                    let active_table = !browsing
                        && self.tabs.get(self.idx).is_some_and(|tab| {
                            tab.p.id == p.id
                                && tab.p.db == p.db
                                && tab.source.as_ref() == Some(&item)
                                && (p.engine != MongoDB || tab.table == *t)
                        });
                    let current = browsing && t == &p.db;
                    let opened = browsing
                        && self
                            .tabs
                            .iter()
                            .any(|tab| tab.p.id == p.id && tab.p.db == *t);
                    if current || opened {
                        if current {
                            ui.painter().rect_filled(
                                rect,
                                5.,
                                brand::accent(ui).gamma_multiply(0.12),
                            );
                        }
                        ui.painter().text(
                            rect.right_center() - vec2(6., 0.),
                            Align2::RIGHT_CENTER,
                            if current { "当前" } else { "已打开" },
                            FontId::proportional(12.),
                            if current {
                                brand::accent(ui)
                            } else {
                                brand::muted(ui)
                            },
                        );
                    } else if active_table {
                        ui.painter()
                            .rect_filled(rect, 6., brand::accent(ui).gamma_multiply(0.12));
                    } else if response.hovered() {
                        ui.painter()
                            .rect_filled(rect, 5., brand::accent(ui).gamma_multiply(0.09));
                    }
                    if browsing {
                        workspace::database_icon(ui, rect.left_center() + vec2(12., 0.))
                    } else {
                        brand::table_icon(ui, rect.left_center() + vec2(12., 0.));
                    }
                    let mut text_rect = rect;
                    if current || opened {
                        text_rect.max.x -= 48.;
                    }
                    let display = workspace::fit_title(ui, &label, text_rect.width() - 32., 13.);
                    ui.painter().with_clip_rect(text_rect).text(
                        rect.left_center() + vec2(28., 0.),
                        Align2::LEFT_CENTER,
                        &display,
                        FontId::proportional(13.),
                        if active_table {
                            brand::accent(ui)
                        } else {
                            ui.visuals().text_color()
                        },
                    );
                    let response = if grouped {
                        response.on_hover_text(format!("{s}.{t}"))
                    } else if display != label {
                        response.on_hover_text(label)
                    } else {
                        response
                    };
                    let response = response
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(if browsing {
                            "双击切换数据库"
                        } else if p.engine == MongoDB {
                            "双击打开 · 右键查看集合设置"
                        } else {
                            "双击打开 · 右键查看结构"
                        });
                    if !browsing {
                        response.context_menu(|ui| {
                            if p.engine != MongoDB && ui.button("查看字段").clicked() {
                                self.open(p.clone(), None);
                                let tab = &mut self.tabs[self.idx];
                                tab.title = format!("{t} · 结构");
                                tab.source = Some(item.clone());
                                tab.sql = db::describe(&p, s, t);
                                tab.run(&self.rt, &c);
                                tab.record = None;
                                ui.close_menu();
                            }
                            let label = if p.engine == MongoDB {
                                "集合设置"
                            } else {
                                "表设置"
                            };
                            if ui.button(format!("查看{label}")).clicked() {
                                self.open_settings(&c, &p, item.clone(), label);
                                ui.close_menu();
                            }
                        });
                    }
                    if response.double_clicked() && (!browsing || !self.sessions.refreshing(&p.id))
                    {
                        if browsing {
                            let mut x = p.clone();
                            x.db = t.clone();
                            self.connect(&c, x)
                        } else {
                            self.open(p.clone(), Some(item))
                        }
                    }
                }
            });
    }
}
