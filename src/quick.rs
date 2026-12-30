mod databases;
use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picker_wraps_cards_and_caps_large_catalogs() {
        assert_eq!(picker_size(96., 1), vec2(214., 88.));
        assert_eq!(picker_size(96., 2), vec2(214., 166.));
        assert_eq!(picker_size(900., 80), vec2(420., 478.));
    }

    #[test]
    fn dismiss_leaves_editor_and_close_only_clears_the_result() {
        let mut t = Tab::new(
            Postgres.new_profile(),
            "快捷查询".into(),
            "select 42".into(),
            String::new(),
            None,
            1,
        );
        t.status = "1 行".into();
        t.grid.cols.push("answer".into());
        t.grid.rows.push(vec![Some("42".into())]);
        t.clear_result();
        assert!(t.status.is_empty() && t.grid.rows.is_empty());
        assert_eq!(t.sql, "select 42");
        let mut q = Quick {
            open: true,
            editing: true,
            query: Some(t),
            ..Default::default()
        };
        q.dismiss();
        assert!(!q.open);
        assert!(q.has_draft());
    }
    #[test]
    fn one_card_per_live_connection_even_before_selecting_a_database() {
        let mut app = App::new(&Context::default());
        let mut p = Postgres.new_profile();
        let mut other = p.clone();
        other.id = "offline".into();
        app.list = vec![p.clone(), other];
        let mut g = Grid::default();
        g.rows = vec![vec![Some("db1".into())], vec![Some("db2".into())]];
        app.accept_verified(p.clone(), g);
        let cards = targets(&app.list, &app.sessions);
        assert_eq!(cards.len(), 1);
        assert!(cards[0].db.is_empty());
        p.db = "db1".into();
        app.accept_verified(p.clone(), Grid::default());
        assert_eq!(targets(&app.list, &app.sessions)[0].db, "db1");
        p.db = "db2".into();
        app.accept_verified(p.clone(), Grid::default());
        let choices = targets(&app.list, &app.sessions);
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].db, "db2");
        app.disconnect(&p.id);
        assert!(targets(&app.list, &app.sessions).is_empty());
    }

    #[test]
    fn selected_database_updates_card_and_workbench_without_opening_a_tab() {
        let mut app = App::new(&Context::default());
        let p = MongoDB.new_profile();
        app.list = vec![p.clone()];
        app.accept_verified(p.clone(), Grid::default());
        app.quick.query = Some(Tab::new(
            p.clone(),
            "quick".into(),
            "{}".into(),
            String::new(),
            None,
            1,
        ));
        let mut catalog = Grid::default();
        catalog.rows.push(vec![Some("devices".into())]);
        app.apply_quick_database(&Context::default(), "analytics".into(), catalog);
        assert_eq!(app.active.as_ref().unwrap().db, "analytics");
        assert_eq!(targets(&app.list, &app.sessions)[0].db, "analytics");
        assert_eq!(app.sessions.open[&p.id].objects[0].1, "devices");
        assert!(!app.sessions.open[&p.id].browsing);
        assert_eq!(app.quick.tab().unwrap().p.db, "analytics");
        assert!(app.tabs.is_empty());
        assert!(app.list[0].db.is_empty());
        let mut next = p.clone();
        next.db = "archive".into();
        app.accept_catalog(next, false, Grid::default(), true);
        assert_eq!(app.quick.tab().unwrap().p.db, "archive");
        assert_eq!(app.quick.tab().unwrap().sql, "{}");
        app.accept_verified(p, Grid::default());
        assert!(app.quick.tab().unwrap().p.db.is_empty());
        assert_eq!(app.quick.tab().unwrap().sql, "{}");
    }

    #[test]
    fn expand_transfers_result_once_and_keeps_existing_tabs() {
        let c = Context::default();
        let mut app = App::new(&c);
        let mut p = Postgres.new_profile();
        p.db = "work".into();
        app.accept_verified(p.clone(), Grid::default());
        app.open(p.clone(), None);
        let mut t = Tab::new(
            p,
            "快捷查询".into(),
            "SELECT 42".into(),
            String::new(),
            None,
            1,
        );
        t.grid.rows.push(vec![Some("42".into())]);
        app.quick.query = Some(t);
        app.promote(&c);
        app.promote(&c);
        assert_eq!(app.tabs.len(), 2);
        assert_ne!(app.tabs[0].id, app.tabs[1].id);
        let tab = &app.tabs[app.idx];
        assert_eq!(tab.sql, "SELECT 42");
        assert_eq!(tab.grid.rows[0][0].as_deref(), Some("42"));
        assert!(tab.job.is_none() && app.quick.query.is_none());
    }

    #[test]
    fn plain_enter_only_executes_once() {
        let key = |modifiers, repeat| Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        };
        let submit = |event: &Event| {
            let mut input = InputState::default();
            input.events.push(event.clone());
            Hotkey::QuickRun
                .binding(&Context::default())
                .consume(&mut input)
        };
        assert!(submit(&key(Modifiers::NONE, false)));
        assert!(!submit(&key(Modifiers::SHIFT, false)));
        assert!(!submit(&key(Modifiers::NONE, true)));
    }
}

fn targets<'a>(list: &[Profile], sessions: &'a sessions::Sessions) -> Vec<&'a Profile> {
    list.iter()
        .filter_map(|saved| sessions.open.get(&saved.id))
        .map(|session| &session.profile)
        .collect()
}

fn database_label(p: &Profile) -> &str {
    if p.db.is_empty() {
        "选择数据库"
    } else {
        &p.db
    }
}

const ROW: f32 = 68.;
const GAP: f32 = 10.;
const NAME_SIZE: f32 = 16.;
const DB_SIZE: f32 = 14.;
const TEXT_X: f32 = 62.;
const SELECTION_SECONDS: f32 = 0.64;
const EDGE: f32 = 10.;
pub(super) const EDITOR: Vec2 = vec2(548., 280.);
const DRAWER_TOP: f32 = EDITOR.y + GAP;
const COLLAPSED_HEIGHT: f32 = DRAWER_TOP + 2. * EDGE + 36.;
pub(super) const FULL_HEIGHT: f32 = DRAWER_TOP + 350.;

fn picker_size(text_width: f32, count: usize) -> Vec2 {
    if count == 0 {
        return vec2(302., 154.);
    }
    vec2(
        (text_width.ceil() + TEXT_X + 18. + 2. * EDGE).clamp(214., 420.),
        2. * EDGE + (ROW + GAP) * count.min(6) as f32 - GAP,
    )
}

fn measure(c: &Context, choices: &[&Profile]) -> Vec2 {
    let width = c.fonts(|fonts| {
        let mut width = 0_f32;
        for p in choices {
            for (s, size) in [(p.name.as_str(), NAME_SIZE), (database_label(p), DB_SIZE)] {
                width = width.max(
                    fonts
                        .layout_no_wrap(s.into(), FontId::proportional(size), Color32::WHITE)
                        .size()
                        .x,
                );
            }
            if width >= 320. {
                break;
            }
        }
        width
    });
    picker_size(width, choices.len())
}

#[derive(Default)]
pub struct Quick {
    open: bool,
    focus: bool,
    expand: bool,
    picker: Vec2,
    glass: Vec<[f32; 5]>,
    count: usize,
    index: usize,
    selected: Option<Instant>,
    pub(super) query: Option<Tab>,
    favorites: favorites::picker::Picker,
    databases: Option<databases::Picker>,
    refocus: bool,
    drawer: bool,
    editing: bool,
    composing: bool,

    serial: u64,
}

impl App {
    pub fn menu_events(&mut self, c: &Context) {
        use menu::Action;
        let Some(menu) = &mut self.menu else { return };
        while let Ok(action) = menu.rx.try_recv() {
            if matches!(action, Action::Quick) && menu.recorder.recording() {
                menu.recorder.global_pressed();
                continue;
            }
            if matches!(action, Action::Quick)
                && self.exit == exit::Exit::Idle
                && self.uninstall.is_none()
                && menu.integration.is_none()
                && menu.permissions.is_none()
                && !menu.recorder.open
            {
                #[cfg(target_os = "windows")]
                if menu.hidden && targets(&self.list, &self.sessions).is_empty() {
                    menu.focus(false);
                    c.request_repaint();
                    continue;
                }
                self.quick.open = true;
                self.quick.focus = true;
            } else {
                self.quick.dismiss();
                menu.focus(false);
                if matches!(action, Action::Exit) {
                    self.exit = exit::Exit::Confirm;
                }
            }
            c.request_repaint();
        }
        if self.exit != exit::Exit::Idle || self.uninstall.is_some() || self.closing.is_some() {
            self.quick.dismiss();
            if menu.hidden {
                menu.focus(false);
            }
        }
    }

    fn promote(&mut self, c: &Context) {
        let Some(mut tab) = self.quick.query.take() else {
            return;
        };
        self.quick.dismiss();
        self.quick.drawer = false;
        self.serial += 1;
        tab.id = self.serial;
        tab.title = format!("快捷查询 {}", self.serial);
        self.idx = self.tabs.len();
        self.tabs.push(tab);
        self.follow_tab(c);
        if let Some(menu) = &mut self.menu {
            menu.focus(false);
        }
        c.request_repaint();
    }

    fn apply_quick_database(&mut self, c: &Context, db: String, grid: Grid) {
        let q = &mut self.quick;
        q.databases = None;
        q.refocus = true;
        q.composing = false;
        let Some(t) = q.query.as_mut() else { return };
        if !self.sessions.open.contains_key(&t.p.id) || !databases::select(t, db) {
            return;
        }
        q.drawer = false;
        let profile = t.p.clone();
        self.sessions.cancel_catalog(&profile.id);
        if profile.engine == TDengine {
            self.accept_td_probe(c, profile, true);
        } else {
            self.accept_catalog(profile, false, grid, true);
        }
    }

    pub fn quick_windows(&mut self, c: &Context) {
        if let Some((db, grid)) = self
            .quick
            .databases
            .as_mut()
            .and_then(databases::Picker::verified)
        {
            self.apply_quick_database(c, db, grid);
            c.request_repaint();
        }
        let q = &mut self.quick;
        if let Some(t) = &q.query {
            if let Some(session) = self.sessions.open.get(&t.p.id) {
                if q.editing
                    && q.selected.is_some()
                    && t.p.db.is_empty()
                    && session.profile.db.is_empty()
                    && session.catalog_ready
                    && session.browsing
                    && t.job.is_none()
                    && !t.edit.dirty()
                    && !t.edit.blocking()
                {
                    q.databases = Some(databases::Picker::cached(session));
                }
            } else {
                q.reset();
            }
        }
        if !q.open {
            if !q.glass.is_empty() {
                q.glass.clear();
                menu::glass(&[], false);
            }
            return;
        }
        let choices = if q.editing {
            Vec::new()
        } else {
            targets(&self.list, &self.sessions)
        };
        let objects = q
            .query
            .as_ref()
            .and_then(|t| {
                self.sessions
                    .open
                    .get(&t.p.id)
                    .filter(|s| s.profile.db == t.p.db)
            })
            .map_or(&[][..], |s| s.objects.as_slice());
        let focus = std::mem::take(&mut q.focus);
        if !q.editing && (focus || choices.len() != q.count || q.picker == Vec2::ZERO) {
            q.picker = measure(c, &choices);
            q.count = choices.len();
        }
        let size = if q.editing {
            let target = if q.query.as_ref().is_none_or(|t| t.status.is_empty()) {
                EDITOR.y
            } else if q.drawer {
                menu::quick_height().clamp(COLLAPSED_HEIGHT, FULL_HEIGHT)
            } else {
                COLLAPSED_HEIGHT
            };
            let duration = if menu::reduce_motion() { 0. } else { 0.18 };
            let height = c.animate_value_with_time(
                Id::new(("quick-drawer-height", q.serial)),
                target,
                duration,
            );
            vec2(EDITOR.x, height.round())
        } else {
            q.picker
        };
        #[cfg(feature = "mirror")]
        if self.mirror.embed_quick {
            if (c.screen_rect().size() - size).length() > 0.5 {
                c.send_viewport_cmd(ViewportCommand::InnerSize(size));
            }
            q.show(
                c,
                (&choices, objects),
                &self.brand,
                &self.rt,
                &self.favorites,
                focus,
            );
            if q.expand || !q.open {
                if q.expand {
                    self.promote(c);
                }
                self.mirror.embed_quick = false;
                c.send_viewport_cmd(ViewportCommand::InnerSize(vec2(1220., 790.)));
                c.request_repaint();
            }
            return;
        }
        let builder = ViewportBuilder::default()
            .with_title("OCE Quick")
            .with_inner_size(size)
            .with_transparent(true)
            .with_resizable(false)
            .with_title_shown(false)
            .with_titlebar_buttons_shown(false)
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_window_level(WindowLevel::AlwaysOnTop);
        #[cfg(target_os = "windows")]
        let builder = builder.with_decorations(false).with_taskbar(false);
        c.show_viewport_immediate(
            ViewportId::from_hash_of("quick-query"),
            builder,
            |ctx, _| {
                shortcut::map_cancel(ctx);
                q.show(
                    ctx,
                    (&choices, objects),
                    &self.brand,
                    &self.rt,
                    &self.favorites,
                    focus,
                );
            },
        );
        menu::glass(&q.glass, c.style().visuals.dark_mode);
        if q.expand {
            self.promote(c);
            return;
        }
        if let Some(menu) = &mut self.menu {
            if !q.open {
                if menu.hidden {
                    menu.hide();
                }
                c.request_repaint();
            } else if focus {
                menu.focus(true);
            }
        }
    }
}

impl Quick {
    // Replacing a connection invalidates any catalog request made with the old profile.
    pub(super) fn reconnect(&mut self, p: &Profile) {
        if let Some(t) = self.query.as_mut().filter(|t| t.p.id == p.id) {
            self.databases = None;
            self.favorites = Default::default();
            self.drawer = false;
            t.job = None;
            t.clear_result();
            t.table.clear();
            t.p = p.clone();
        }
    }

    // A workbench switch must never retarget a running query or discard staged edits.
    pub(super) fn follow_database(&mut self, p: &Profile) {
        if let Some(t) = &mut self.query
            && t.p.id == p.id
            && t.p.db != p.db
            && databases::select(t, p.db.clone())
        {
            t.p = p.clone();
            self.databases = None;
            self.favorites = Default::default();
            self.drawer = false;
            self.refocus = true;
            self.composing = false;
        }
    }

    fn dismiss(&mut self) {
        self.databases = None;
        self.favorites = Default::default();
        self.refocus = false;
        self.expand = false;
        self.open = false;
        self.editing = false;
        self.selected = None;
        self.composing = false;
    }
    pub fn has_draft(&self) -> bool {
        self.query
            .as_ref()
            .is_some_and(|t| !t.sql.trim().is_empty())
    }
    pub fn tab(&self) -> Option<&Tab> {
        self.query.as_ref()
    }
    pub fn busy(&self) -> bool {
        self.query.as_ref().is_some_and(|t| t.job.is_some())
    }
    pub fn reset(&mut self) {
        self.databases = None;
        self.favorites = Default::default();
        self.refocus = false;
        self.editing = false;
        self.composing = false;
        self.query = None;
        self.selected = None;

        self.drawer = false;
    }

    fn show(
        &mut self,
        c: &Context,
        (choices, objects): (&[&Profile], &[(String, String)]),
        brand: &brand::Brand,
        rt: &tokio::runtime::Runtime,
        library: &favorites::Library,
        opening: bool,
    ) {
        self.glass.clear();
        let escape = self.databases.is_none()
            && !self.favorites.open
            && self
                .query
                .as_ref()
                .is_none_or(|t| t.form.is_none() && !t.complete.active())
            && self.query.as_ref().is_none_or(|t| !t.edit.blocking())
            && !self.composing
            && c.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let leave = c.input(|i| {
            i.viewport().close_requested()
                // AppKit makes the picker key after this first viewport pass.
                || (!opening && !self.editing
                    && self.selected.is_none()
                    && !i.focused
                    && i.events
                        .iter()
                        .any(|e| matches!(e, Event::WindowFocused(false))))
        });
        if escape || leave {
            self.dismiss();
            c.request_repaint_of(ViewportId::ROOT);
            return;
        }
        CentralPanel::default()
            .frame(Frame::NONE.inner_margin(EDGE))
            .show(c, |ui| {
                let screen = c.screen_rect();
                let surface = |rect| {
                    ui.painter().rect(
                        rect,
                        16.,
                        brand::canvas(ui.visuals().dark_mode),
                        ui.visuals().widgets.noninteractive.bg_stroke,
                        StrokeKind::Inside,
                    );
                };
                if self.editing {
                    surface(Rect::from_min_size(screen.min, EDITOR));
                    if screen.height() > DRAWER_TOP + 2. * EDGE {
                        let mut drawer = screen;
                        drawer.min.y += DRAWER_TOP;
                        surface(drawer);
                    }
                    self.editor(ui, rt, library, brand, objects);
                } else {
                    if choices.is_empty() {
                        surface(screen);
                    }
                    self.cards(ui, choices, brand);
                }
            });
        if let Some(t) = self.query.as_mut() {
            if self.editing
                && let Some(picker) = &mut self.databases
            {
                if picker.show(c, t, rt) {
                    self.databases = None;
                    self.refocus = true;
                    self.composing = false;
                    c.request_repaint();
                }
            } else if self.editing && self.favorites.open {
                if self.favorites.show(c, library, t, &mut self.serial) {
                    self.drawer = false;
                    self.composing = false;
                }
                if !self.favorites.open {
                    self.refocus = true;
                    c.request_repaint();
                }
            }
            t.edit_dialog(c, rt);
            t.parameters(c, rt);
        }
    }

    fn cards(&mut self, ui: &mut Ui, choices: &[&Profile], brand: &brand::Brand) {
        if choices.is_empty() {
            workspace::empty(ui, "暂无已连接的数据库", "请先在工作台建立连接");
            return;
        }
        let progress = self
            .selected
            .map(|at| (at.elapsed().as_secs_f32() / SELECTION_SECONDS).min(1.))
            .unwrap_or(0.);
        if self.selected.is_some() {
            ui.ctx().request_repaint();
            if progress >= 1. {
                self.editing = true;
                return;
            }
        }
        // Let the outline bloom before the other cards slide away.
        let slide = ((progress - 0.14) / 0.76).clamp(0., 1.);
        let slide = slide * slide * (3. - 2. * slide);
        let fade = ((progress - 0.76) / 0.24).clamp(0., 1.);
        self.index = self.index.min(choices.len() - 1);
        let mut pick = false;
        let mut arrow = false;
        if self.selected.is_none() {
            ui.input_mut(|i| {
                if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    self.index = (self.index + 1) % choices.len();
                    arrow = true;
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    self.index = (self.index + choices.len() - 1) % choices.len();
                    arrow = true;
                }
                pick = i.consume_key(Modifiers::NONE, Key::Enter);
            });
        }
        let available = ui.available_height();
        ui.spacing_mut().item_spacing.y = GAP;
        let mut cards = ScrollArea::vertical().id_salt("quick-cards");
        if arrow {
            cards = cards.vertical_scroll_offset(
                (self.index as f32 * (ROW + GAP) + ROW * 0.5 - available / 2.).max(0.),
            );
        }
        cards.show_rows(ui, ROW, choices.len(), |ui, range| {
            for i in range {
                let p = choices[i];
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());

                if self.selected.is_none() && response.clicked() {
                    self.index = i;
                    pick = true;
                }
                let active = i == self.index;
                let over = response.hovered() && self.selected.is_none();
                let lift = ui
                    .ctx()
                    .animate_bool_with_time(response.id.with("lift"), over, 0.14);
                let tilt = response
                    .hover_pos()
                    .map_or(0., |pos| (pos.x - rect.center().x) / rect.width());
                response.on_hover_cursor(CursorIcon::PointingHand);
                let mut r = rect
                    .expand2(vec2(2.8, 1.2) * lift)
                    .translate(vec2(tilt * lift, -1.4 * lift));
                if !active {
                    r = r.translate(vec2(-(r.width() + EDGE) * slide, 0.));
                }
                let bounds = ui
                    .clip_rect()
                    .expand(EDGE - 2.)
                    .intersect(ui.ctx().screen_rect().shrink(2.));
                // Give the hover shadow and outward pulse room beyond the scroll clip.
                let mut pnt = ui.painter().clone();
                pnt.set_clip_rect(bounds);
                let opacity = if active { 1. - fade } else { 1. - slide };
                pnt.multiply_opacity(opacity);
                let blue = brand::accent(ui);
                let pulse = if active {
                    (progress * std::f32::consts::PI).sin()
                } else {
                    0.
                };
                if opacity > 0. && r.intersects(bounds) {
                    self.glass
                        .push([r.left(), r.top(), r.width(), r.height(), opacity]);
                }
                pnt.add(
                    epaint::Shadow {
                        offset: [0, 2],
                        blur: 6,
                        spread: 0,
                        color: Color32::from_black_alpha((28. + lift * 24.) as u8),
                    }
                    .as_shape(r.shrink(1.), 14.),
                );
                if pulse > 0. {
                    for j in 0..5 {
                        let extent = (progress.sqrt() * 8. - j as f32).max(0.);
                        pnt.rect_stroke(
                            r.expand(extent),
                            14. + extent,
                            Stroke::new(
                                1.3_f32,
                                blue.gamma_multiply(pulse * (0.68 - j as f32 * 0.12)),
                            ),
                            StrokeKind::Inside,
                        );
                    }
                }
                let dark = ui.visuals().dark_mode;
                let tint = ui.visuals().panel_fill.lerp_to_gamma(
                    blue,
                    0.08 * lift + 0.12 * pulse + if active { 0.12 } else { 0. },
                );
                pnt.rect_filled(r, 14., tint.gamma_multiply(if dark { 0.72 } else { 0.54 }));
                // A soft reflection fades down the glass, leaving the bottom edge clear.
                let sheen = if dark { 0.09 } else { 0.40 };
                let mut shine = Mesh::default();
                for i in 0..=8 {
                    let angle = i as f32 * std::f32::consts::FRAC_PI_2 / 8.;
                    let y = 14. * (1. - angle.cos());
                    let inset = 14. * (1. - angle.sin());
                    let color =
                        Color32::WHITE.gamma_multiply((sheen + lift * 0.09) * (1. - y / ROW * 2.));
                    shine.colored_vertex(r.left_top() + vec2(inset, y), color);
                    shine.colored_vertex(
                        r.right_top() + vec2(-inset, y),
                        color.gamma_multiply(0.44),
                    );
                }
                shine.colored_vertex(r.left_center(), Color32::TRANSPARENT);
                shine.colored_vertex(r.right_center(), Color32::TRANSPARENT);
                for i in (0..18).step_by(2) {
                    shine.add_triangle(i, i + 1, i + 2);
                    shine.add_triangle(i + 2, i + 1, i + 3);
                }
                pnt.add(shine);
                if active {
                    pnt.rect_filled(
                        Rect::from_center_size(r.left_center() + vec2(5., 0.), vec2(3., 20.)),
                        2.,
                        blue.gamma_multiply(0.8),
                    );
                }
                let m = r.left_center();
                let logo = 34. + lift * 1.5;
                let original_opacity = ui.painter().opacity();
                ui.multiply_opacity(opacity);
                brand.logo(p.engine, logo).paint_at(
                    ui,
                    Rect::from_center_size(m + vec2(32. + lift, 0.), Vec2::splat(logo)),
                );
                ui.set_opacity(original_opacity);
                let text = pnt.with_clip_rect(r.shrink(7.).intersect(bounds));
                text.text(
                    m + vec2(TEXT_X + lift * 2., -11.5),
                    Align2::LEFT_CENTER,
                    &p.name,
                    FontId::proportional(NAME_SIZE),
                    ui.visuals().strong_text_color(),
                );
                text.text(
                    m + vec2(TEXT_X + lift * 2., 11.5),
                    Align2::LEFT_CENTER,
                    database_label(p),
                    FontId::proportional(DB_SIZE),
                    brand::muted(ui),
                );
            }
        });
        if pick {
            let profile = choices[self.index];
            if !self.query.as_ref().is_some_and(|t| {
                t.p.id == profile.id && (profile.db.is_empty() || t.p.db == profile.db)
            }) {
                if let Some(old) = self.query.as_mut()
                    && (old.edit.dirty() || old.edit.busy())
                {
                    self.editing = true;
                    self.drawer = true;
                    old.edit.notice = "切换连接前，请先确认写入或刷新放弃修改。".into();
                    return;
                }
                self.reset();
                self.serial += 1;
                self.query = Some(Tab::new(
                    profile.clone(),
                    "快捷查询".into(),
                    String::new(),
                    String::new(),
                    None,
                    self.serial,
                ));
            }
            self.selected = Some(Instant::now());
            ui.ctx().request_repaint();
        }
    }

    fn editor(
        &mut self,
        ui: &mut Ui,
        rt: &tokio::runtime::Runtime,
        library: &favorites::Library,
        brand: &brand::Brand,
        objects: &[(String, String)],
    ) {
        let t = self.query.as_mut().unwrap();
        t.poll_result();
        let c = ui.ctx().clone();
        let first = self.selected.take().is_some();
        let refocus = std::mem::take(&mut self.refocus);
        let count = if t.p.db.is_empty() {
            0
        } else {
            library.count_for(&t.p)
        };
        let modal = t.form.is_some() || self.favorites.open || self.databases.is_some();
        let id = ui.id().with(("quick-sql", t.id));
        let mut run = false;
        if !modal && !t.edit.blocking() && c.memory(|m| m.has_focus(id)) {
            let submit = Hotkey::QuickRun.binding(&c);
            c.input_mut(|i| {
                let ime = self.composing
                    || i.events
                        .iter()
                        .any(|e| matches!(e, Event::Ime(ImeEvent::Commit(_))));
                for e in &i.events {
                    match e {
                        Event::Ime(ImeEvent::Preedit(s)) => self.composing = !s.is_empty(),
                        Event::Ime(ImeEvent::Disabled | ImeEvent::Commit(_)) => {
                            self.composing = false
                        }
                        _ => {}
                    }
                }
                if !ime && !self.composing {
                    run = submit.consume(i);
                }
            });
        }
        let has_result = !t.status.is_empty();
        let fade = c.animate_bool_with_time(id.with("appear"), !first, 0.17);
        if first {
            c.request_repaint();
        }
        let area = ui.available_rect_before_wrap();
        // Extra viewport height belongs exclusively to the result drawer.
        let mut edit = area;
        edit.max.y = edit.min.y + EDITOR.y - 2. * EDGE;
        edit = edit.translate(vec2((1. - fade) * 18., 0.));
        ui.scope_builder(UiBuilder::new().max_rect(edit), |ui| {
            ui.shrink_clip_rect(edit.expand(EDGE));
            ui.set_opacity(fade);
            workspace::surface(ui).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                if t.p.engine == MongoDB {
                    let room = if count == 0 {
                        f32::INFINITY
                    } else {
                        ui.available_width() - if t.sql.trim().is_empty() { 105. } else { 42. }
                    };
                    ui.add(
                        TextEdit::singleline(&mut t.table)
                            .hint_text("集合名")
                            .interactive(!modal)
                            .desired_width(room),
                    );
                    ui.separator();
                }
                // Keep scrolling, cursor tracking and placeholder painting below the collection row.
                let mut body = ui.available_rect_before_wrap();
                body.max.y = edit.bottom() - 42.;
                body.max.x -= 28.;
                let mut editor = ui.new_child(
                    UiBuilder::new()
                        .id_salt(id)
                        .max_rect(body)
                        .layout(Layout::top_down(Align::Min)),
                );
                editor.shrink_clip_rect(body);
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(&mut editor, |ui| {
                        if t.p.engine != MongoDB {
                            t.complete.keys(ui);
                        }
                        let mut output = TextEdit::multiline(&mut t.sql)
                            .interactive(!modal)
                            .id(id)
                            .code_editor()
                            .frame(false)
                            .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                            .desired_width(f32::INFINITY)
                            .desired_rows(1)
                            .min_size(ui.available_size())
                            .hint_text(if t.p.engine == MongoDB {
                                "JSON 筛选条件或聚合管道".to_owned()
                            } else {
                                format!("输入 SQL，按 {} 执行", Hotkey::QuickRun.label(&c))
                            })
                            .layouter(&mut editor::highlight)
                            .show(ui);
                        if t.p.engine != MongoDB {
                            t.complete
                                .show(ui, &mut output, &mut t.sql, objects, &t.grid.cols);
                        }
                        if !modal && (first || refocus) {
                            output.response.request_focus();
                        }
                        if let Some(r) = output.cursor_range {
                            t.selection = (r.primary.ccursor.index, r.secondary.ccursor.index);
                        }
                    });
            });
        });
        if databases::Picker::button(ui, edit, t, brand) && !modal {
            self.databases = Some(databases::Picker::load(rt, &c, &t.p));
            c.request_repaint();
        }
        if count > 0 && self.databases.is_none() {
            self.favorites.button(ui, edit, t, count);
        }
        let button = Rect::from_center_size(edit.right_bottom() - vec2(22., 22.), vec2(28., 28.));
        let expand = ui
            .interact(button, id.with("expand"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("在完整工作台中打开");
        let color = if expand.hovered() {
            brand::accent(ui)
        } else {
            brand::muted(ui)
        };
        let painter = ui.painter();
        if expand.hovered() {
            painter.rect_filled(button, 7., color.gamma_multiply(0.12));
        }
        for sign in [-1., 1.] {
            let corner = button.center() + vec2(6., -6.) * sign;
            painter.line(
                vec![
                    corner - vec2(5., 0.) * sign,
                    corner,
                    corner + vec2(0., 5.) * sign,
                ],
                Stroke::new(1.7_f32, color),
            );
        }
        if t.p.db.is_empty() && (expand.clicked() || run) && self.databases.is_none() {
            self.databases = Some(databases::Picker::load(rt, &c, &t.p));
            c.request_repaint();
        } else if expand.clicked() && !t.p.db.is_empty() {
            self.expand = true;
            return;
        }
        if run
            && !t.p.db.is_empty()
            && self.databases.is_none()
            && !self.favorites.open
            && t.job.is_none()
            && !t.sql.trim().is_empty()
        {
            self.drawer = true;
            c.request_repaint();
            if t.p.engine == MongoDB && t.table.trim().is_empty() && !t.edit.dirty() {
                t.clear_result();
                t.error = "请填写集合名".into();
                t.status = "失败".into();
            } else {
                t.run(rt, &c);
            }
        }
        let mut panel = area;
        panel.min.y += DRAWER_TOP;
        if !has_result || panel.height() < 32. {
            return;
        }
        ui.scope_builder(UiBuilder::new().max_rect(panel), |ui| {
            ui.set_clip_rect(panel);
            workspace::surface(ui)
                .inner_margin(Margin::symmetric(12, 0))
                .show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    let (bar, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::hover());
                    let (handle, close) = bar.split_left_right_at_x(bar.right() - 26.);
                    let toggle = if t.has_pages() {
                        let (left, actions) = handle.split_left_right_at_x(handle.right() - 194.);
                        let (pager, arrow) = actions.split_left_right_at_x(handle.right() - 26.);
                        ui.scope_builder(
                            UiBuilder::new()
                                .max_rect(pager)
                                .layout(Layout::left_to_right(Align::Center)),
                            |ui| t.pager(ui, rt),
                        );
                        ui.interact(left, id.with("toggle"), Sense::click_and_drag())
                            .union(ui.interact(arrow, id.with("arrow"), Sense::click_and_drag()))
                    } else {
                        ui.interact(handle, id.with("toggle"), Sense::click_and_drag())
                    };
                    let close = ui
                        .interact(close, id.with("close"), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("关闭结果");
                    if close.hovered() {
                        ui.painter().rect_filled(
                            close.rect.shrink2(vec2(1., 5.)),
                            6.,
                            brand::muted(ui).gamma_multiply(0.13),
                        );
                    }
                    for dy in [-4., 4.] {
                        let delta = vec2(4., dy);
                        ui.painter().line_segment(
                            [close.rect.center() - delta, close.rect.center() + delta],
                            Stroke::new(1.5_f32, brand::muted(ui)),
                        );
                    }
                    if close.clicked() && !t.edit.busy() {
                        if t.edit.dirty() {
                            t.edit.notice = "本页有待提交修改，请先确认，或刷新放弃修改。".into();
                            return;
                        }
                        t.job = None;
                        t.clear_result();
                        self.drawer = false;

                        c.memory_mut(|m| m.request_focus(id));
                        c.request_repaint();
                        return;
                    }
                    let color = if t.error.is_empty() {
                        brand::muted(ui)
                    } else {
                        ui.visuals().error_fg_color
                    };
                    let status = if t.grid.limited {
                        format!("{} · 已截断", t.status)
                    } else {
                        t.status.clone()
                    };
                    ui.painter().text(
                        bar.left_center(),
                        Align2::LEFT_CENTER,
                        status,
                        FontId::proportional(12.),
                        color,
                    );
                    ui.painter().rect_filled(
                        Rect::from_center_size(bar.center(), vec2(34., 3.)),
                        2.,
                        brand::muted(ui).gamma_multiply(0.45),
                    );
                    let at = handle.right_center() - vec2(13., 0.);
                    let d = if self.drawer { 2. } else { -2. };
                    ui.painter().line(
                        vec![at + vec2(-4., -d), at + vec2(0., d), at + vec2(4., -d)],
                        Stroke::new(1.5_f32, color),
                    );
                    let toggle = toggle.on_hover_cursor(CursorIcon::PointingHand);
                    let drag = toggle.drag_delta().y;
                    if toggle.clicked() || (toggle.dragged() && drag.abs() > 0.5) {
                        self.drawer = if toggle.clicked() {
                            !self.drawer
                        } else {
                            drag < 0.
                        };
                        c.memory_mut(|m| m.request_focus(id));
                        c.request_repaint();
                    }
                    if panel.height() > 82. {
                        if !t.error.is_empty() {
                            ScrollArea::vertical().show(ui, |ui| ui.colored_label(color, &t.error));
                        } else if t.job.is_some() {
                            ui.spinner();
                        } else if !t.grid.cols.is_empty() {
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    t.edit_buttons(ui, rt);
                                });
                            });
                            workspace::result(ui, t);
                        } else {
                            ui.label(&t.grid.message);
                        }
                    }
                });
        });
    }
}
