pub mod activity;
pub(crate) mod picker;
use super::*;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct Query {
    #[serde(default)]
    group: String,
    #[serde(default)]
    ai: bool,
    id: u64,
    name: String,
    connection: String,
    engine: config::Engine,
    database: String,
    collection: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<(String, String)>,
    sql: String,
}

impl Query {
    fn capture(t: &Tab) -> Self {
        Self {
            group: String::new(),
            ai: false,
            id: t.favorite.unwrap_or_default(),
            name: t.title.clone(),
            connection: t.p.id.clone(),
            engine: t.p.engine,
            database: t.p.db.clone(),
            collection: if t.p.engine == MongoDB {
                t.table.clone()
            } else {
                String::new()
            },
            source: t.source.clone(),
            sql: t.sql.clone(),
        }
    }
    fn profile<'a>(&self, list: &'a [Profile]) -> Option<&'a Profile> {
        list.iter()
            .find(|p| p.id == self.connection && p.engine == self.engine)
    }
    fn matches(&self, list: &[Profile], filter: &str) -> bool {
        filter.is_empty()
            || [&self.name, &self.database, &self.collection]
                .iter()
                .any(|v| v.to_lowercase().contains(filter))
            || self
                .profile(list)
                .is_some_and(|p| p.name.to_lowercase().contains(filter))
    }
}

enum Dialog {
    Search,
    Save(Query, Option<u64>),
    Delete(Query),
}

#[derive(Default)]
pub struct Library {
    items: Vec<Query>,
    dialog: Option<Dialog>,
    focus: bool,
    filter: String,
    selected: usize,
    collapsed: bool,
    pending: Option<Query>,
    error: String,
    locked: bool,
}

fn read(path: &Path) -> Result<Vec<Query>> {
    if !path.try_exists()? {
        return Ok(vec![]);
    }
    let items: Vec<Query> = serde_json::from_slice(&fs::read(path)?)?;
    let mut ids = std::collections::HashSet::new();
    ensure!(
        items.iter().all(|q| q.id != 0 && ids.insert(q.id)),
        "收藏编号无效"
    );
    Ok(items)
}

impl Library {
    pub fn load() -> Self {
        match read(&config::file().with_file_name("favorites.json")) {
            Ok(items) => Self {
                items,
                ..Default::default()
            },
            Err(e) => Self {
                locked: true,
                error: format!("无法读取收藏，已暂停保存。{e}"),
                ..Default::default()
            },
        }
    }
    fn write(&mut self, path: &Path, mut q: Query, delete: bool) -> Result<Query> {
        ensure!(!self.locked, "收藏文件读取失败，已停止写入");
        ensure!(
            read(path)? == self.items,
            "收藏已被其他窗口修改，请重新启动 OCE 后再保存"
        );
        let mut next = self.items.clone();
        if delete {
            next.retain(|v| v.id != q.id);
        } else {
            q.name = q.name.trim().to_string();
            ensure!(!q.name.is_empty(), "请输入收藏名称");
            ensure!(!q.sql.trim().is_empty(), "查询内容为空，请先输入查询");
            ensure!(
                q.engine != MongoDB || !q.collection.trim().is_empty(),
                "请先填写集合名称"
            );
            ensure!(
                !next.iter().any(|v| v.id != q.id
                    && v.connection == q.connection
                    && v.database == q.database
                    && v.name == q.name),
                "此数据库中已有同名收藏，请换个名称"
            );
            if template::structured(&q.sql) {
                let spec = template::spec(&q.sql)?;
                q.group = q.group.trim().to_owned();

                ensure!(
                    q.engine != MongoDB || spec["table"] == q.collection,
                    "table 必须与集合名一致"
                );
            } else {
                q.group.clear();
                q.ai = false;
            }
            if q.id == 0 {
                q.id = next
                    .iter()
                    .map(|v| v.id)
                    .max()
                    .unwrap_or(0)
                    .checked_add(1)
                    .ok_or_else(|| anyhow::anyhow!("收藏编号已用尽"))?;
                next.insert(0, q.clone());
            } else {
                *next
                    .iter_mut()
                    .find(|v| v.id == q.id)
                    .ok_or_else(|| anyhow::anyhow!("找不到收藏"))? = q.clone();
            }
        }
        config::atomic_write(path, &serde_json::to_vec_pretty(&next)?)?;
        self.items = next;
        Ok(q)
    }
    fn show(&mut self, d: Dialog) {
        self.focus = true;
        self.filter.clear();
        self.selected = 0;
        if !self.locked {
            self.error.clear();
        }
        self.dialog = Some(d);
    }
    pub fn visible(&self) -> bool {
        self.dialog.is_some()
    }
    fn capture(&self, t: &Tab) -> Query {
        let mut q = Query::capture(t);
        if template::structured(&q.sql)
            && let Some(prev) = self.items.iter().find(|v| v.id == q.id)
        {
            q.group = prev.group.clone();
            // Editing the template requires fresh consent before exposing it to MCP.
            q.ai = prev.ai && q.sql == prev.sql;
        }
        q
    }
    pub fn tab_star(&mut self, ui: &mut Ui, t: &Tab, rect: Rect, pill: Rect) {
        let r = ui
            .interact(rect, ui.id().with(("favorite", t.id)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let saved = t.favorite.is_some();
        let changed = t
            .favorite
            .and_then(|id| self.items.iter().find(|q| q.id == id))
            .is_some_and(|q| q.sql != t.sql || q.collection != t.table && t.p.engine == MongoDB);
        if saved || ui.rect_contains_pointer(pill) {
            star(ui, rect.center(), saved, r.hovered());
            if changed {
                ui.painter()
                    .circle_filled(rect.right_top() + vec2(-3., 7.), 3., brand::accent(ui));
            }
        }

        if r.on_hover_text(format!(
            "{}  {}",
            if saved {
                "更新收藏"
            } else {
                "收藏查询"
            },
            Hotkey::Save.label(ui.ctx())
        ))
        .clicked()
        {
            let q = self.capture(t);
            self.show(Dialog::Save(q, Some(t.id)));
        }
    }
}
fn star(ui: &Ui, m: Pos2, filled: bool, hover: bool) {
    let color = if filled || hover {
        if ui.visuals().dark_mode {
            Color32::from_rgb(239, 191, 108)
        } else {
            Color32::from_rgb(198, 132, 32)
        }
    } else {
        brand::muted(ui)
    };
    let vertices: Vec<_> = (0..10)
        .map(|n| {
            m + Vec2::angled((n as f32 - 2.5) * std::f32::consts::PI / 5.)
                * if n % 2 == 0 { 7.5 } else { 3.8 }
        })
        .collect();
    if filled {
        for i in (0..10).step_by(2) {
            ui.painter().add(Shape::convex_polygon(
                vec![m, vertices[(i + 9) % 10], vertices[i], vertices[i + 1]],
                color,
                Stroke::NONE,
            ));
        }
    }
    ui.painter()
        .add(Shape::closed_line(vertices, Stroke::new(1.25_f32, color)));
}

#[derive(Clone, Copy)]
enum MenuItem {
    Open,
    Rename,
    Delete,
}

impl MenuItem {
    fn clicked(self, ui: &mut Ui) -> bool {
        let label = match self {
            Self::Open => "打开查询",
            Self::Rename => "重命名",
            Self::Delete => "删除收藏…",
        };
        ui.spacing_mut().item_spacing.y = 1.;
        let width = 120.;
        let muted = brand::muted(ui);
        let (rect, response) = ui.allocate_exact_size(vec2(width, 31.), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        let highlighted = response.hovered() || response.has_focus();
        let accent = if matches!(self, Self::Delete) {
            if ui.visuals().dark_mode {
                Color32::from_rgb(235, 190, 135)
            } else {
                Color32::from_rgb(160, 81, 40)
            }
        } else {
            brand::accent(ui)
        };
        if highlighted {
            ui.painter()
                .rect_filled(rect, 6., accent.gamma_multiply(0.11));
        }
        let color = if highlighted { accent } else { muted };
        self.icon(ui.painter(), rect.left_center() + vec2(17., 0.), color);
        ui.painter().text(
            rect.left_center() + vec2(35., 0.),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.),
            if highlighted {
                accent
            } else {
                ui.visuals().text_color()
            },
        );
        response.on_hover_cursor(CursorIcon::PointingHand).clicked()
    }

    fn icon(self, p: &Painter, center: Pos2, color: Color32) {
        let stroke = Stroke::new(1.35_f32, color);
        let line = |points: &[(f32, f32)]| {
            p.line(
                points.iter().map(|&(x, y)| center + vec2(x, y)).collect(),
                stroke,
            );
        };
        match self {
            Self::Open => {
                line(&[(-1., -5.), (-6., -5.), (-6., 6.), (5., 6.), (5., 1.)]);
                line(&[(-1., 1.), (6., -6.)]);
                line(&[(1., -6.), (6., -6.), (6., -1.)]);
            }
            Self::Rename => {
                line(&[
                    (-6., 6.),
                    (-5., 2.5),
                    (3.5, -6.),
                    (6., -3.5),
                    (-2.5, 5.),
                    (-6., 6.),
                ]);
                line(&[(1., -3.5), (3.5, -1.)]);
                line(&[(1., 6.), (6., 6.)]);
            }
            Self::Delete => {
                line(&[(-6., -4.), (6., -4.)]);
                line(&[(-2., -6.5), (2., -6.5)]);
                line(&[(-4.5, -4.), (-4., 6.), (4., 6.), (4.5, -4.)]);
                for x in [-1.5, 1.5] {
                    line(&[(x, -1.), (x, 3.)]);
                }
            }
        }
    }
}

impl App {
    fn persist_favorite(&mut self, q: Query, tab: Option<u64>, delete: bool) -> Result<()> {
        let q =
            self.favorites
                .write(&config::file().with_file_name("favorites.json"), q, delete)?;
        for t in &mut self.tabs {
            if delete && t.favorite == Some(q.id) {
                t.favorite = None;
            } else if !delete && (Some(t.id) == tab || t.favorite == Some(q.id)) {
                t.title = q.name.clone();
                t.favorite = Some(q.id);
            }
        }
        if self
            .favorites
            .pending
            .as_ref()
            .is_some_and(|pending| pending.id == q.id)
        {
            self.favorites.pending = (!delete).then_some(q);
        }
        if !delete {
            self.favorites.collapsed = false;
        }
        Ok(())
    }
    fn open_favorite(&mut self, c: &Context, q: Query) {
        self.favorites.pending = None;
        if let Some(i) = self.tabs.iter().position(|t| t.favorite == Some(q.id)) {
            self.catalog_open = false;
            self.idx = i;
            self.follow_tab(c);
            return;
        }
        let Some(mut p) = q.profile(&self.list).cloned() else {
            self.warning = "原连接已移除或数据库类型已改变，无法打开此收藏。".into();
            return;
        };
        if let Some(s) = self.sessions.open.get(&p.id) {
            p = s.profile.clone();
            if p.db == q.database && !s.browsing {
                self.restore_favorite(p, q);
                return;
            }
        } else if !self.prepare_connection(&mut p) {
            if self.draft.is_some() {
                self.favorites.pending = Some(q);
            }
            return;
        }
        p.db = q.database.clone();
        self.favorites.pending = Some(q);
        self.connect(c, p);
    }
    fn restore_favorite(&mut self, p: Profile, q: Query) {
        self.activate(p.clone());
        self.serial += 1;
        let table = if p.engine == MongoDB {
            q.collection
        } else {
            q.source
                .as_ref()
                .map(|(_, table)| table.clone())
                .unwrap_or_default()
        };
        let mut tab = Tab::new(p, q.name, q.sql, table, q.source, self.serial);
        tab.favorite = (q.id != 0).then_some(q.id);
        self.idx = self.tabs.len();
        self.catalog_open = false;
        self.tabs.push(tab);
    }
    pub(super) fn resume_favorite(&mut self, c: &Context, p: &Profile) {
        if let Some(q) = self.favorites.pending.take()
            && q.connection == p.id
            && q.engine == p.engine
        {
            self.open_favorite(c, q);
        }
    }
    pub(super) fn favorite_keys(&mut self, c: &Context) {
        if self.draft.is_none()
            && let Some(q) = self.favorites.pending.take()
        {
            if self.sessions.refreshing(&q.connection) {
                self.favorites.pending = Some(q);
            } else if let Some(p) = self
                .active
                .clone()
                .filter(|p| p.id == q.connection && p.engine == q.engine && p.db == q.database)
                && self
                    .sessions
                    .open
                    .get(&q.connection)
                    .is_some_and(|s| !s.browsing && s.profile.db == q.database)
            {
                self.restore_favorite(p, q);
            }
        }
        if self.draft.is_some()
            || self.closing.is_some()
            || self.uninstall.is_some()
            || self.exit != exit::Exit::Idle
            || self.favorites.visible()
            || self.menu.as_ref().is_some_and(|m| {
                m.permissions.is_some() || m.integration.is_some() || m.recorder.open
            })
            || self.tabs.get(self.idx).is_some_and(|t| t.edit.blocking())
        {
            return;
        }
        if self.history_keys(c) {
            return;
        }
        if Hotkey::Find.consume(c) {
            self.favorites.show(Dialog::Search);
            return;
        }
        let Some(t) = self.tabs.get(self.idx).filter(|t| {
            self.active
                .as_ref()
                .is_some_and(|p| p.id == t.p.id && p.db == t.p.db)
        }) else {
            return;
        };
        if t.settings.is_some() {
            return;
        }
        let copy = Hotkey::SaveAs.consume(c);
        if copy || Hotkey::Save.consume(c) {
            let mut q = self.favorites.capture(t);
            let id = t.id;
            if copy {
                q.id = 0;
                q.ai = false;
                q.group.clear();
                q.name.push_str(" 副本");
            }
            if q.id == 0 || template::structured(&q.sql) {
                self.favorites.show(Dialog::Save(q, Some(id)));
            } else if let Err(e) = self.persist_favorite(q.clone(), Some(id), false) {
                self.favorites.show(Dialog::Save(q, Some(id)));
                self.favorites.error = e.to_string();
            }
        }
    }
    pub(super) fn favorite_sidebar(&mut self, ui: &mut Ui) {
        let lib = &mut self.favorites;
        if lib.locked {
            ui.colored_label(ui.visuals().error_fg_color, &lib.error);
            return;
        }
        let Some(active) = &self.active else {
            if !lib.items.is_empty()
                && ui
                    .button(format!("搜索收藏查询    {}", Hotkey::Find.label(ui.ctx())))
                    .clicked()
            {
                lib.show(Dialog::Search);
            }
            return;
        };
        let count = lib
            .items
            .iter()
            .filter(|q| q.connection == active.id)
            .count();
        let muted = brand::muted(ui);
        // Allocate buttons first so their measured widths cannot grow the panel each frame.
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 25.),
            Layout::right_to_left(Align::Center),
            |ui| {
                if ui
                    .small_button(Hotkey::Find.label(ui.ctx()))
                    .on_hover_text("搜索全部连接的收藏")
                    .clicked()
                {
                    lib.show(Dialog::Search);
                }
                if ui
                    .small_button("模板")
                    .on_hover_text("参数模板与联合查询")
                    .clicked()
                {
                    self.activity.open = Some(activity::Section::Templates);
                }
                let (rect, r) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 25.), Sense::click());
                let m = rect.left_center() + vec2(10., 0.);
                let v = if lib.collapsed {
                    vec2(3., 0.)
                } else {
                    vec2(0., 3.)
                };
                let w = v.rot90();
                ui.painter().line(
                    vec![m - v * 0.5 + w, m + v * 0.5, m - v * 0.5 - w],
                    Stroke::new(1.4_f32, muted),
                );
                workspace::caption(
                    ui,
                    Rect::from_min_max(rect.min + vec2(22., 0.), rect.max),
                    &format!("收藏查询    {count}"),
                    muted,
                    13.,
                );
                if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    lib.collapsed = !lib.collapsed;
                }
            },
        );
        let mut open = None;
        let mut action = None;
        if !lib.collapsed && count > 0 {
            ScrollArea::vertical()
                .id_salt(("favorites", &active.id))
                .max_height((ui.available_height() * 0.27).clamp(36., 160.))
                .show(ui, |ui| {
                    for q in lib.items.iter().filter(|q| q.connection == active.id) {
                        let current = self
                            .tabs
                            .get(self.idx)
                            .is_some_and(|t| t.favorite == Some(q.id))
                            && active.db == q.database;
                        let (rect, r) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 26.), Sense::click());
                        if current || r.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                6.,
                                brand::accent(ui).gamma_multiply(if current {
                                    0.11
                                } else {
                                    0.055
                                }),
                            );
                        }
                        self.brand.logo(q.engine, 17.).paint_at(
                            ui,
                            Rect::from_center_size(
                                rect.left_center() + vec2(15., 0.),
                                Vec2::splat(17.),
                            ),
                        );
                        let db = ui.painter().layout(
                            if q.ai {
                                format!("MCP · {}", q.database)
                            } else {
                                q.database.clone()
                            },
                            FontId::proportional(11.5),
                            muted,
                            f32::INFINITY,
                        );
                        let mut name = rect.shrink2(vec2(8., 0.));
                        name.min.x += 24.;
                        let right = name.right();
                        name.max.x -= db.size().x.min(rect.width() * 0.36) + 10.;
                        workspace::caption(
                            ui,
                            name,
                            &q.name,
                            if current {
                                brand::accent(ui)
                            } else {
                                ui.visuals().text_color()
                            },
                            13.,
                        );
                        let mut badge = name;
                        badge.min.x = name.max.x + 10.;
                        badge.max.x = right;
                        workspace::caption(ui, badge, &q.database, muted, 11.5);
                        if r.double_clicked() {
                            open = Some(q.clone());
                        }
                        r.context_menu(|ui| {
                            if MenuItem::Open.clicked(ui) {
                                open = Some(q.clone());
                                ui.close_menu();
                            }
                            if MenuItem::Rename.clicked(ui) {
                                action = Some(Dialog::Save(q.clone(), None));
                                ui.close_menu();
                            }
                            ui.add(Separator::default().spacing(9.));
                            if MenuItem::Delete.clicked(ui) {
                                action = Some(Dialog::Delete(q.clone()));
                                ui.close_menu();
                            }
                        });
                        r.on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(format!(
                                "{} / {} / {}\n双击打开 · 右键管理",
                                q.engine.title(),
                                q.database,
                                q.name
                            ));
                    }
                });
        }
        ui.separator();
        if let Some(d) = action {
            lib.show(d);
        }
        if let Some(q) = open {
            self.open_favorite(ui.ctx(), q);
        }
    }

    pub(super) fn favorite_dialog(&mut self, c: &Context) {
        let lib = &mut self.favorites;
        let Some(mut dialog) = lib.dialog.take() else {
            return;
        };
        let mut open = None;
        let mut next = None;
        let mut confirm = false;
        let mut cancel = false;
        let first = std::mem::take(&mut lib.focus);
        let enter = c.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let response = Modal::new(Id::new("favorites-dialog"))
            .frame(
                Frame::window(&c.style())
                    .inner_margin(18)
                    .corner_radius(14.),
            )
            .show(c, |ui| {
                ui.set_width(if matches!(dialog, Dialog::Search) {
                    440.
                } else {
                    338.
                });
                ui.spacing_mut().item_spacing.y = 9.;
                if let Dialog::Search = dialog {
                    let key = c.input_mut(|i| {
                        if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                            1
                        } else if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                            -1
                        } else {
                            0
                        }
                    });
                    let r = ui.add(
                        TextEdit::singleline(&mut lib.filter)
                            .desired_width(f32::INFINITY)
                            .margin(9)
                            .hint_text("搜索收藏、连接、数据库或集合"),
                    );
                    if first {
                        r.request_focus();
                    }
                    if r.changed() {
                        lib.selected = 0;
                    }
                    let filter = lib.filter.trim().to_lowercase();
                    let hits: Vec<_> = lib
                        .items
                        .iter()
                        .filter(|q| q.matches(&self.list, &filter))
                        .collect();
                    if hits.is_empty() {
                        ui.weak(if lib.items.is_empty() {
                            format!(
                                "还没有收藏。在查询标签中按 {} 保存。",
                                Hotkey::Save.label(c)
                            )
                        } else {
                            "没有匹配的收藏".to_owned()
                        });
                    } else {
                        lib.selected = lib.selected.saturating_add_signed(key).min(hits.len() - 1);
                        if enter {
                            open = Some(hits[lib.selected].clone());
                        }
                        ui.spacing_mut().item_spacing.y = 2.;
                        ScrollArea::vertical().max_height(264.).show(ui, |ui| {
                            for (i, q) in hits.iter().copied().enumerate() {
                                let (rect, r) = ui.allocate_exact_size(
                                    vec2(ui.available_width(), 48.),
                                    Sense::click(),
                                );
                                if i == lib.selected || r.hovered() {
                                    ui.painter().rect_filled(
                                        rect,
                                        8.,
                                        brand::accent(ui).gamma_multiply(if i == lib.selected {
                                            0.12
                                        } else {
                                            0.06
                                        }),
                                    );
                                }
                                if key != 0 && i == lib.selected {
                                    r.scroll_to_me(None);
                                }
                                self.brand.logo(q.engine, 22.).paint_at(
                                    ui,
                                    Rect::from_center_size(
                                        rect.left_center() + vec2(22., 0.),
                                        Vec2::splat(22.),
                                    ),
                                );
                                let mut label = rect;
                                label.min.x += 44.;
                                label.max.x -= 12.;
                                workspace::caption(
                                    ui,
                                    label.translate(vec2(0., -9.)),
                                    &q.name,
                                    ui.visuals().text_color(),
                                    14.,
                                );
                                let owner = q
                                    .profile(&self.list)
                                    .map_or("原连接不可用", |p| p.name.as_str());
                                let mut path = format!("{owner}  /  {}", q.database);
                                if !q.collection.is_empty() {
                                    path.push_str(&format!("  /  {}", q.collection));
                                }
                                workspace::caption(
                                    ui,
                                    label.translate(vec2(0., 10.)),
                                    &path,
                                    brand::muted(ui),
                                    12.,
                                );
                                if r.clicked() {
                                    open = Some(q.clone());
                                }
                                r.context_menu(|ui| {
                                    if MenuItem::Delete.clicked(ui) {
                                        next = Some(Dialog::Delete(q.clone()));
                                        ui.close_menu();
                                    }
                                });
                            }
                        });
                        ui.separator();
                        ui.weak(format!(
                            "↑ ↓ 选择      回车打开      {} 取消",
                            Hotkey::Cancel.label(c)
                        ));
                    }
                } else {
                    let (q, delete, title, label) = match &mut dialog {
                        Dialog::Save(q, tab) => {
                            let heading = if q.id == 0 {
                                "收藏查询"
                            } else if tab.is_some() {
                                "更新收藏"
                            } else {
                                "重命名收藏"
                            };
                            (q, false, heading, "保存")
                        }
                        Dialog::Delete(q) => (q, true, "删除收藏？", "删除"),
                        _ => unreachable!(),
                    };
                    ui.horizontal(|ui| {
                        ui.add(self.brand.logo(q.engine, 21.));
                        ui.heading(title);
                    });
                    let owner = q
                        .profile(&self.list)
                        .map_or("原连接不可用", |p| p.name.as_str());
                    ui.add(
                        Label::new(
                            RichText::new(format!("{owner}   /   {}", q.database))
                                .color(brand::muted(ui))
                                .size(13.),
                        )
                        .truncate(),
                    );
                    ui.separator();
                    if delete {
                        ui.label(format!("将删除「{}」。已打开的查询标签会保留。", q.name));
                    } else {
                        ui.visuals_mut().extreme_bg_color = ui.visuals().faint_bg_color;
                        ui.strong("收藏名称");
                        let mut name = TextEdit::singleline(&mut q.name)
                            .desired_width(f32::INFINITY)
                            .margin(8)
                            .char_limit(100)
                            .hint_text("收藏名称")
                            .show(ui);
                        if first {
                            name.response.request_focus();
                            name.state
                                .cursor
                                .set_char_range(Some(text::CCursorRange::two(
                                    text::CCursor::new(0),
                                    text::CCursor::new(q.name.chars().count()),
                                )));
                            name.state.store(ui.ctx(), name.response.id);
                        }
                        if template::structured(&q.sql) {
                            ui.label("联合查询组（选填）");
                            ui.add(
                                TextEdit::singleline(&mut q.group)
                                    .desired_width(f32::INFINITY)
                                    .margin(8)
                                    .hint_text("填写相同组名，可一起执行")
                                    .char_limit(50),
                            );
                            ui.checkbox(&mut q.ai, "允许 MCP 在共享本库时列出并执行此模板");
                        }
                    }
                    if !lib.error.is_empty() {
                        ui.colored_label(ui.visuals().error_fg_color, &lib.error);
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            confirm = if delete {
                                ui.button(RichText::new(label).color(ui.visuals().error_fg_color))
                                    .clicked()
                            } else {
                                primary(ui, label).clicked() || enter
                            };
                            cancel = ui.button("取消").clicked();
                        });
                    });
                }
            });
        if cancel || response.should_close() {
            return;
        }
        if let Some(d) = next {
            self.favorites.show(d);
            return;
        }
        if let Some(q) = open {
            self.open_favorite(c, q);
            return;
        }
        if confirm {
            let result = match &dialog {
                Dialog::Save(q, t) => self.persist_favorite(q.clone(), *t, false),
                Dialog::Delete(q) => self.persist_favorite(q.clone(), None, true),
                _ => unreachable!(),
            };
            match result {
                Ok(()) => return,
                Err(e) => self.favorites.error = e.to_string(),
            }
        }
        self.favorites.dialog = Some(dialog);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_saved_password_does_not_trigger_another_prompt() {
        let c = Context::default();
        let mut app = App::new(&c);
        let mut p = Postgres.new_profile();
        p.needs_password = true;
        p.encrypted = Some(
            serde_json::from_value(serde_json::json!({
                "nonce": vec![0u8; 12], "ciphertext": []
            }))
            .unwrap(),
        );
        app.list = vec![p.clone()];
        let query = Query::capture(&Tab::new(
            p.clone(),
            "test".into(),
            String::new(),
            String::new(),
            None,
            1,
        ));
        app.open_favorite(&c, query.clone());
        assert!(app.draft.is_none() && app.favorites.pending.is_none());
        assert_eq!(app.sessions.status(&p.id), sessions::Status::Failed);
        app.list[0].encrypted = None;
        app.list[0].remember = false;
        app.open_favorite(&c, query);
        assert!(
            app.login == Some(auth::Login::Normal)
                && app.draft.is_some()
                && app.favorites.pending.is_some()
        );
    }

    #[test]
    fn save_copy_rename_delete_and_reject_stale_writes() -> Result<()> {
        let mut p = MongoDB.new_profile();
        p.db = "inventory".into();
        p.password = "connection-secret".into();
        let path = std::env::temp_dir().join(format!("oce-favorites-{}.json", p.id));
        let mut t = Tab::new(
            p,
            "设备".into(),
            r#"{"online":true}"#.into(),
            "devices".into(),
            None,
            1,
        );
        t.grid.rows.push(vec![Some("result-secret".into())]);
        let mut lib = Library::default();
        let first = lib.write(&path, Query::capture(&t), false)?;
        let data = fs::read_to_string(&path)?;
        assert!(!data.contains("secret"));
        assert!(read(&path)? == lib.items);
        assert!(lib.write(&path, Query::capture(&t), false).is_err());
        let mut copy = Query::capture(&t);
        copy.name = "备用".into();
        let second = lib.write(&path, copy, false)?;
        assert_ne!(first.id, second.id);
        let mut changed = first.clone();
        changed.name = "重命名".into();
        lib.write(&path, changed, false)?;
        assert_eq!(read(&path)?[1].name, "重命名");
        lib.write(&path, second, true)?;
        assert_eq!(read(&path)?.len(), 1);
        fs::write(&path, "[]")?;
        assert!(lib.write(&path, first, true).is_err());
        assert_eq!(lib.items.len(), 1);
        assert_eq!(fs::read_to_string(&path)?, "[]");
        fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn restores_target_without_executing_or_replacing_open_edits() {
        let c = Context::default();
        let mut app = App::new(&c);
        for (id, engine) in [Postgres, ClickHouse, MongoDB, TDengine]
            .into_iter()
            .enumerate()
        {
            let mut p = engine.new_profile();
            p.db = "reporting".into();
            p.name = "Warehouse".into();
            app.list.push(p.clone());
            app.accept_verified(p.clone(), Grid::default());
            let t = Tab::new(
                p.clone(),
                "查询".into(),
                if engine == MongoDB {
                    "{}".into()
                } else {
                    "SELECT 4".into()
                },
                "devices".into(),
                None,
                11,
            );
            let mut q = Query::capture(&t);
            q.id = id as u64 + 1;
            assert!(q.matches(&app.list, "warehouse"));
            assert!(q.matches(&app.list, "reporting"));
            app.open_favorite(&c, q.clone());
            assert!(!app.catalog_open);
            let tab = &mut app.tabs[app.idx];
            assert_eq!(tab.p.id, p.id);
            assert_eq!(tab.p.db, p.db);
            assert_eq!(tab.sql, q.sql);
            assert_eq!(tab.table, q.collection);
            assert!(tab.job.is_none() && tab.grid.rows.is_empty());
            tab.sql = "unsaved".into();
            app.catalog_open = true;
            app.open_favorite(&c, q);
            assert!(!app.catalog_open);
            assert_eq!(app.tabs.len(), id + 1);
            assert_eq!(app.tabs[app.idx].sql, "unsaved");
        }
    }
}

pub(crate) fn shared(
    p: &Profile,
    name: &str,
    args: &serde_json::Map<String, serde_json::Value>,
) -> Result<serde_json::Value> {
    let items = read(&config::file().with_file_name("favorites.json"))
        .map_err(|_| anyhow::anyhow!("收藏读取失败"))?;
    shared_items(&items, p, name, args)
}
fn shared_items(
    items: &[Query],
    p: &Profile,
    name: &str,
    args: &serde_json::Map<String, serde_json::Value>,
) -> Result<serde_json::Value> {
    use serde_json::json;
    let mut permitted = items.iter().filter(|q| {
        q.ai && q.engine == p.engine
            && q.connection == p.id
            && q.database == p.db
            && template::structured(&q.sql)
    });
    if name == "oce_favorites" {
        ensure!(args.is_empty(), "无效参数");
        let mut list = vec![];
        for q in permitted {
            list.push(json!({"id":q.id,"name":q.name,"parameters":template::names(&q.sql)?}));
        }
        return Ok(json!({"favorites":list}));
    }
    ensure!(
        name == "oce_run_favorite" && args.len() == 2 && args.contains_key("params"),
        "无效参数"
    );
    let q = permitted
        .find(|q| Some(q.id) == args.get("id").and_then(|v| v.as_u64()))
        .ok_or_else(|| anyhow::anyhow!("当前库未共享该模板"))?;
    template::bind(&q.sql, &args["params"])
}

#[test]
fn ai_templates_require_opt_in_query_permission_and_exact_target() {
    use serde_json::json;
    let mut p = Postgres.new_profile();
    p.db = "inventory".into();
    let t = Tab::new(
        p.clone(),
        "设备".into(),
        r#"@query {"table":"devices","filter":{"id":"{{id}}"}}"#.into(),
        String::new(),
        None,
        1,
    );
    let mut q = Query::capture(&t);
    q.id = 12;
    let args = json!({"id":12,"params":{"id":"001"}});
    let run = |q: &Query, p: &Profile| {
        shared_items(
            std::slice::from_ref(q),
            p,
            "oce_run_favorite",
            args.as_object().unwrap(),
        )
    };
    assert!(run(&q, &p).is_err());
    q.ai = true;
    assert_eq!(run(&q, &p).unwrap()["filter"]["id"], "001");
    let list = shared_items(&[q.clone()], &p, "oce_favorites", &Default::default()).unwrap();
    assert_eq!(
        list,
        json!({"favorites":[{"name":"设备","id":12,"parameters":["id"]}]})
    );
    let mut wrong = p.clone();
    wrong.db = "other".into();
    assert!(run(&q, &wrong).is_err());
    wrong = p.clone();
    wrong.id.push('2');
    assert!(run(&q, &wrong).is_err());
    q.sql = "SELECT 1".into();
    assert!(run(&q, &p).is_err());
    let off = mcp::Permissions {
        query: false,
        ..Default::default()
    };
    assert!(!off.allows("oce_favorites") && !off.allows("oce_run_favorite"));
}
