#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod auth;
mod edit;
mod favorites;
mod template;
mod tools;
#[cfg(target_os = "windows")]
mod windows;

use auth::Failure;
mod brand;
mod config;
mod db;
mod documents;
mod editor;
mod exit;
mod local_password;
mod mcp;
mod menu;
#[cfg(feature = "mirror")]
mod mirror;
mod nodes;
mod paging;
mod quick;
mod schema;
mod sessions;
mod shortcut;
use shortcut::Command as Hotkey;
mod sql;
mod uninstall;
mod usage;
mod workspace;
use config::{Engine::*, Profile};
use db::Grid;
use eframe::egui::*;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
const BLUE: Color32 = Color32::from_rgb(93, 95, 202);
fn main() -> eframe::Result {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--mcp")) {
        if mcp::stdio().is_err() {
            std::process::exit(1)
        }
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    if let Err(error) = config::private_dir(config::file().parent().unwrap()) {
        windows::alert(&format!("无法保护 OCE 数据目录，已停止启动。{error}"));
        std::process::exit(1);
    }
    let mut opts = eframe::NativeOptions {
        // eframe chooses alpha support for every Metal surface from the root viewport.
        viewport: ViewportBuilder::default()
            .with_transparent(true)
            .with_icon(eframe::icon_data::from_png_bytes(brand::ICON).expect("OCE icon"))
            .with_inner_size([1220., 790.])
            .with_min_inner_size([900., 600.]),
        ..Default::default()
    };
    opts.wgpu_options.desired_maximum_frame_latency = Some(1);
    eframe::run_native(
        "OCE",
        opts,
        Box::new(|cc| {
            // Keep alpha-capable Metal surfaces for Quick, but restore the native main window background.
            cc.egui_ctx
                .send_viewport_cmd(ViewportCommand::Transparent(false));
            let mut app = App::new(&cc.egui_ctx);
            let menu = menu::Menu::new(&cc.egui_ctx);
            app.menu = Some(menu);
            Ok(Box::new(app))
        }),
    )
}
struct Job {
    rx: mpsc::Receiver<Result<Grid, Failure>>,
    task: tokio::task::JoinHandle<()>,
    at: Instant,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.task.abort()
    }
}
fn start(
    rt: &tokio::runtime::Runtime,
    c: &Context,
    p: Profile,
    q: String,
    t: String,
    request: db::Request,
) -> Job {
    let (tx, rx) = mpsc::channel();
    let ctx = c.clone();
    let task = rt.spawn(async move {
        let result = tokio::time::timeout(Duration::from_secs(65), db::execute(p, q, t, request))
            .await
            .map_err(|_| Failure::from("请求超时"))
            .and_then(|r| {
                r.map_err(|err| {
                    if auth::authentication_error(&err) {
                        Failure::Authentication
                    } else {
                        Failure::Other(format!("{err:#}"))
                    }
                })
            });
        let _ = tx.send(result);
        ctx.request_repaint();
    });
    Job {
        rx,
        task,
        at: Instant::now(),
    }
}
fn poll(job: &mut Option<Job>) -> Option<(Result<Grid, Failure>, u128)> {
    let j = job.as_ref()?;
    let result = match j.rx.try_recv() {
        Ok(r) => r,
        Err(mpsc::TryRecvError::Empty) => return None,
        Err(_) => Err("任务意外结束".into()),
    };
    let ms = j.at.elapsed().as_millis();
    *job = None;
    Some((result, ms))
}
struct Tab {
    form: Option<template::Form>,
    record: Option<String>,
    complete: tools::Complete,
    export: Option<tools::Export>,
    exporting: Option<tools::ExportTask>,
    favorite: Option<u64>,
    p: Profile,
    title: String,
    sql: String,
    table: String,
    source: Option<(String, String)>,
    job: Option<Job>,
    grid: Grid,
    documents: documents::Documents,
    edit: edit::Edit,
    replay: Option<(String, String)>,
    page: Option<paging::Page>,
    reset_scroll: bool,
    widths: Vec<f32>,
    resized: bool,
    numeric: Vec<bool>,
    status: String,
    error: String,
    selection: (usize, usize),
    id: u64,
}
impl Tab {
    fn new(
        p: Profile,
        title: String,
        sql: String,
        table: String,
        item: Option<(String, String)>,
        id: u64,
    ) -> Self {
        Self {
            p,
            title,
            sql,
            table,
            form: None,
            record: None,
            complete: Default::default(),
            export: None,
            exporting: None,
            favorite: None,
            source: item,
            job: None,
            grid: Default::default(),
            documents: Default::default(),
            edit: Default::default(),
            replay: None,
            page: None,
            reset_scroll: true,
            widths: vec![],
            resized: false,
            numeric: vec![],
            status: String::new(),
            error: String::new(),
            selection: (0, 0),
            id,
        }
    }
    fn clear_result(&mut self) {
        self.grid = Grid::default();
        self.documents = Default::default();
        self.edit = Default::default();
        self.replay = None;
        self.page = None;
        self.reset_scroll = true;
        self.widths.clear();
        self.numeric.clear();
        self.resized = false;
        self.status.clear();
        self.error.clear();
    }
    fn poll_result(&mut self) {
        if let Some((r, ms)) = poll(&mut self.job) {
            match r {
                Ok(mut g) => {
                    if let Some(page) = &mut self.page {
                        page.accept(&mut g);
                    }
                    self.status = format!(
                        "{}  ·  {ms} ms",
                        if g.rows.is_empty() && !g.message.is_empty() {
                            g.message.clone()
                        } else {
                            format!("{} 行", g.rows.len())
                        }
                    );
                    self.widths = workspace::column_widths(&g);
                    self.resized = false;
                    self.numeric = workspace::numeric_columns(&g);
                    self.grid = g
                }
                Err(e) => {
                    self.error = e.to_string();
                    self.status = "失败".into()
                }
            }
        }
    }
    fn execute_query(&mut self, rt: &tokio::runtime::Runtime, c: &Context) {
        if self.job.is_some() {
            return;
        }
        if template::structured(&self.sql) {
            let mut form = template::Form::default();
            match form.add(&self.sql) {
                Ok(()) => self.form = Some(form),
                Err(e) => {
                    self.error = e.to_string();
                    self.status = "模板无效".into();
                }
            }
            return;
        }
        let (a, b) = self.selection;
        let q = if a != b {
            self.sql
                .chars()
                .skip(a.min(b))
                .take(a.abs_diff(b))
                .collect()
        } else if self.p.engine == MongoDB {
            self.sql.clone()
        } else {
            sql::current(&self.sql, a).into()
        };
        if q.trim().is_empty() {
            return;
        }
        self.record = Some(q.clone());
        if paging::automatic(&self.p, &q) {
            self.page = Some(paging::Page::new(q, self.table.clone()));
            self.load_page(rt, c, 0);
        } else {
            self.clear_result();
            let refreshable = match self.p.engine {
                MongoDB => paging::mongo_read(&q, false),
                _ => {
                    sql::read_query(&q, false)
                        && q.trim_start().to_ascii_lowercase().starts_with("select")
                }
            };
            if refreshable {
                self.replay = Some((q.clone(), self.table.clone()));
            }
            self.status = "执行中…".into();
            self.job = Some(start(
                rt,
                c,
                self.p.clone(),
                q,
                self.table.clone(),
                db::Request::Query,
            ))
        }
    }
}
struct App {
    activity: favorites::activity::Activity,
    favorites: favorites::Library,
    brand: brand::Brand,
    menu: Option<menu::Menu>,
    quick: quick::Quick,
    usage: usage::Monitor,
    rt: tokio::runtime::Runtime,
    list: Vec<Profile>,
    active: Option<Profile>,
    sessions: sessions::Sessions,
    closing: Option<String>,
    exit: exit::Exit,
    uninstall: Option<uninstall::Confirmation>,
    filter: String,

    test: Option<Job>,
    draft: Option<Profile>,
    login: Option<auth::Login>,
    #[cfg(target_os = "macos")]
    offer_keychain: bool,
    focus_password: bool,
    saving: bool,
    nodes: nodes::NodeForm,
    notice: String,
    warning: String,
    tabs: Vec<Tab>,
    idx: usize,
    serial: u64,

    delete: bool,
    locked: bool,
    #[cfg(feature = "mirror")]
    mirror: mirror::Bridge,
}
fn primary(ui: &mut Ui, s: &str) -> Response {
    let id = ui.next_auto_id();
    let over = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let glow = ui.ctx().animate_bool_with_time(id.with("glow"), over, 0.14);
    ui.add(
        Button::new(RichText::new(s).color(Color32::WHITE))
            .fill(BLUE.lerp_to_gamma(Color32::from_rgb(77, 66, 204), glow))
            .corner_radius(8.)
            .min_size(vec2(88., 30.)),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
}
const INPUT_PADDING: Margin = Margin::symmetric(11, 0);
fn input<'a>(v: &'a mut String, width: f32, secret: bool) -> TextEdit<'a> {
    TextEdit::singleline(v)
        .password(secret)
        .vertical_align(Align::Center)
        .frame(false)
        .margin(INPUT_PADDING)
        .min_size(vec2(width, 36.))
        .desired_width(width - INPUT_PADDING.sum().x)
}
fn field(ui: &mut Ui, width: f32, name: &str, v: &mut String, secret: bool) -> Response {
    ui.allocate_ui_with_layout(vec2(width, 56.), Layout::top_down(Align::Min), |ui| {
        ui.spacing_mut().item_spacing.y = 4.;
        let label = ui.label(RichText::new(name).size(13.).color(brand::muted(ui)));
        let slot = ui.painter().add(Shape::Noop);
        let r = ui
            .add(
                input(v, width, secret)
                    .id_salt(if secret { "密码" } else { name })
                    .hint_text(if name == "数据库" {
                        "选填，留空列出所有库"
                    } else {
                        ""
                    }),
            )
            .labelled_by(label.id);
        if secret && let Some(mut state) = text_edit::TextEditState::load(ui.ctx(), r.id) {
            state.clear_undoer();
            state.store(ui.ctx(), r.id);
        }
        let focus = ui
            .ctx()
            .animate_bool_with_time(r.id.with("focus"), r.has_focus(), 0.12);
        let edge = brand::muted(ui)
            .gamma_multiply(if r.hovered() { 0.48 } else { 0.16 })
            .lerp_to_gamma(brand::accent(ui), focus);
        let fill = if ui.visuals().dark_mode {
            Color32::from_rgb(41, 46, 56)
        } else {
            ui.visuals().extreme_bg_color
        };
        // egui 0.31 returns the inner text area, excluding the input padding.
        let outer = r.rect + INPUT_PADDING;
        ui.painter().set(slot, Shape::rect_filled(outer, 8., fill));
        ui.painter().rect_stroke(
            outer,
            8.,
            Stroke::new(1. + 0.6 * focus, edge),
            StrokeKind::Inside,
        );
        r
    })
    .inner
}
fn apply_theme(c: &Context, theme: Theme) {
    c.set_theme(theme);
    // The macOS title bar belongs to the native window, outside egui's canvas.
    c.send_viewport_cmd(ViewportCommand::SetTheme(match theme {
        Theme::Dark => SystemTheme::Dark,
        Theme::Light => SystemTheme::Light,
    }));
}

impl App {
    fn new(c: &Context) -> Self {
        if let Some(theme) = config::load_theme() {
            apply_theme(c, theme);
        }
        #[cfg(feature = "mirror")]
        if std::env::var_os("OCE_TEST_DARK").is_some() {
            apply_theme(c, Theme::Dark)
        }
        let mut f = FontDefinitions::default();
        #[cfg(target_os = "macos")]
        let font = std::path::PathBuf::from("/System/Library/Fonts/Menlo.ttc");
        #[cfg(target_os = "windows")]
        let font = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_default())
            .join("Fonts/consola.ttf");
        if let Ok(bytes) = std::fs::read(font) {
            f.font_data
                .insert("system-mono".into(), FontData::from_owned(bytes).into());
            f.families
                .get_mut(&FontFamily::Monospace)
                .unwrap()
                .insert(0, "system-mono".into());
        }
        let noto = FontData::from_static(include_bytes!("../assets/NotoSansSC-Regular.ttf")).tweak(
            FontTweak {
                y_offset_factor: -0.035,
                ..Default::default()
            },
        );
        f.font_data.insert("noto-sc".into(), noto.into());
        f.families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, "noto-sc".into());
        f.families
            .get_mut(&FontFamily::Monospace)
            .unwrap()
            .push("noto-sc".into());
        c.set_fonts(f);
        c.all_styles_mut(|s| {
            s.animation_time = 0.14;
            let dark = s.visuals.dark_mode;
            s.visuals.window_stroke = Stroke::new(
                1_f32,
                if dark {
                    Color32::from_white_alpha(14)
                } else {
                    Color32::from_black_alpha(19)
                },
            );
            s.visuals.popup_shadow = brand::shadow(dark, 4, 22, 17);
            s.visuals.window_shadow = brand::shadow(dark, 6, 30, 20);
            s.visuals.widgets.inactive.corner_radius = CornerRadius::same(7);
            s.visuals.widgets.hovered.corner_radius = CornerRadius::same(7);
            s.visuals.widgets.active.corner_radius = CornerRadius::same(7);
            if s.visuals.dark_mode {
                s.visuals.panel_fill = Color32::from_rgb(47, 48, 55);
                s.visuals.error_fg_color = Color32::from_rgb(231, 193, 137);
                s.visuals.warn_fg_color = Color32::from_rgb(211, 198, 166);
                s.visuals.window_fill = Color32::from_rgb(54, 55, 63);
                s.visuals.extreme_bg_color = Color32::from_rgb(41, 42, 48);
                s.visuals.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(222, 222, 230);
                s.visuals.widgets.inactive.fg_stroke.color = Color32::from_rgb(229, 229, 235);
                s.visuals.widgets.noninteractive.bg_stroke.color = Color32::from_rgb(65, 66, 75);
            } else {
                s.visuals.override_text_color = None;
                s.visuals.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(38, 40, 51);
                s.visuals.hyperlink_color = Color32::from_rgb(66, 78, 206);
            }
            s.spacing.item_spacing = vec2(8., 8.);
            s.spacing.scroll.bar_width = s.spacing.scroll.floating_width;
            s.spacing.button_padding = vec2(10., 6.);
            s.visuals.selection.bg_fill = if s.visuals.dark_mode {
                Color32::from_rgb(68, 68, 104)
            } else {
                Color32::from_rgb(224, 226, 254)
            };
            s.visuals.selection.stroke.color = if s.visuals.dark_mode {
                Color32::WHITE
            } else {
                Color32::from_rgb(35, 62, 145)
            };
            if !s.visuals.dark_mode {
                s.visuals.panel_fill = Color32::from_rgb(249, 249, 250);
                s.visuals.extreme_bg_color = Color32::from_rgb(248, 248, 250);
                s.visuals.window_fill = Color32::from_rgb(248, 248, 250);
                s.visuals.widgets.noninteractive.bg_stroke.color = Color32::from_rgb(224, 225, 231);
            }

            let neutral = s.visuals.widgets.noninteractive.fg_stroke.color;
            s.visuals.widgets.inactive.bg_fill = s.visuals.panel_fill.lerp_to_gamma(neutral, 0.12);
            s.visuals.widgets.inactive.weak_bg_fill = neutral.gamma_multiply(0.045);
            s.visuals.widgets.hovered.weak_bg_fill = neutral.gamma_multiply(0.09);
            s.visuals.widgets.hovered.bg_stroke = Stroke::new(1_f32, neutral.gamma_multiply(0.13));
            s.visuals.widgets.active.weak_bg_fill = neutral.gamma_multiply(0.13);
            s.text_styles
                .insert(TextStyle::Body, FontId::proportional(14.));
            s.text_styles
                .insert(TextStyle::Monospace, FontId::monospace(15.));
        });
        let items = config::load();
        let warning = items
            .as_ref()
            .err()
            .map(|x| x.to_string())
            .unwrap_or_default();
        Self {
            activity: favorites::activity::Activity::load(),
            favorites: favorites::Library::load(),
            brand: brand::Brand::new(c),
            menu: None,
            quick: Default::default(),
            usage: Default::default(),
            rt: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap(),
            locked: items.is_err(),
            list: items.unwrap_or_default(),
            warning,
            active: None,
            sessions: Default::default(),
            closing: None,
            exit: Default::default(),
            uninstall: None,
            filter: String::new(),

            test: None,
            draft: None,
            login: None,
            #[cfg(target_os = "macos")]
            offer_keychain: false,
            focus_password: false,
            saving: false,
            nodes: Default::default(),
            notice: String::new(),
            tabs: vec![],
            idx: 0,
            serial: 0,

            delete: false,
            #[cfg(feature = "mirror")]
            mirror: Default::default(),
        }
    }
    fn edit(&mut self, p: Profile) {
        self.clear_profile_notice();
        self.login = None;
        self.saving = false;
        self.delete = false;
        self.test = None;
        self.nodes = nodes::NodeForm::new(&p);
        self.draft = Some(p)
    }
    fn open(&mut self, p: Profile, item: Option<(String, String)>) {
        self.serial += 1;
        let (title, sql, table) = if let Some((s, t)) = &item {
            (
                if p.engine == Postgres {
                    format!("{s}.{t}")
                } else {
                    t.clone()
                },
                db::preview(&p, s, t),
                t.clone(),
            )
        } else {
            (
                format!("查询 {}", self.serial),
                if p.engine == MongoDB {
                    "{}".into()
                } else {
                    String::new()
                },
                String::new(),
            )
        };
        let tab = Tab::new(p, title, sql, table, item, self.serial);
        self.idx = self.tabs.len();
        self.tabs.push(tab)
    }
    fn dialog(&mut self, c: &Context) {
        let Some(mut p) = self.draft.take() else {
            return;
        };
        let mut keep = true;
        if let Some((r, ms)) = poll(&mut self.test) {
            let saving = std::mem::take(&mut self.saving);
            match r {
                Ok(grid) if saving => match self.commit_verified(&p, grid) {
                    Ok(()) => {
                        self.login = None;
                        self.resume_favorite(c, &p);
                        c.request_repaint();
                        return;
                    }
                    Err(e) => self.profile_error(e),
                },
                Ok(_) => self.notice = format!("连接成功 · {ms} ms"),
                Err(err) => {
                    if matches!(err, Failure::Authentication) {
                        p.password = String::new();
                        self.focus_password = true;
                    }
                    self.notice = err.to_string();
                }
            }
        }
        if self.login.is_some() {
            if self.password_dialog(c, &mut p) {
                self.draft = Some(p)
            } else {
                self.login = None;
                self.test = None;
                self.saving = false;
            }
            return;
        }
        let modal = Modal::new(Id::new("profile"))
            .frame(
                Frame::window(&c.style())
                    .inner_margin(22)
                    .corner_radius(12.),
            )
            .show(c, |ui| {
                ui.set_width(496.);
                ui.spacing_mut().item_spacing = vec2(12., 12.);
                ui.horizontal(|ui| {
                    ui.image((self.brand.mark.id(), Vec2::splat(30.)));
                    ui.heading(if self.list.iter().any(|x| x.id == p.id) {
                        "编辑连接"
                    } else {
                        "新建连接"
                    });
                    if self.sessions.open.contains_key(&p.id) {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new("仅保存的设置将在重连后生效")
                                    .size(12.)
                                    .color(brand::muted(ui)),
                            );
                        });
                    }
                });
                ScrollArea::vertical()
                    .id_salt("connection_form")
                    .max_height((c.screen_rect().height() - 225.).max(250.))
                    .show(ui, |ui| {
                        ui.add_enabled_ui(!self.saving, |ui| {
                            ui.add_space(3.);
                            if let Some(kind) = self.brand.choices(ui, Some(p.engine)) {
                                if kind != p.engine {
                                    p = kind.new_profile();
                                    self.nodes = nodes::NodeForm::new(&p);
                                    self.clear_profile_notice();
                                    self.test = None;
                                    self.delete = false;
                                }
                            }
                            ui.add_space(3.);
                            ui.horizontal_top(|ui| {
                                field(ui, 242., "连接名称", &mut p.name, false);
                                field(ui, 242., "数据库", &mut p.db, false);
                            });
                            self.nodes.show(ui, &mut p, &mut self.notice);
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut p.tls, "使用 TLS 加密");
                                if p.engine == TDengine {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.selectable_value(&mut p.ws, true, "WebSocket");
                                        ui.selectable_value(&mut p.ws, false, "REST");
                                        ui.weak("协议");
                                    });
                                }
                            });
                            let tint = brand::accent(ui)
                                .gamma_multiply(if ui.visuals().dark_mode { 0.09 } else { 0.045 });
                            Frame::new()
                                .fill(tint)
                                .corner_radius(12.)
                                .inner_margin(14)
                                .show(ui, |ui| {
                                    ui.set_width(468.);
                                    ui.horizontal(|ui| {
                                        ui.strong("身份验证");
                                        auth::picker(ui, &mut p.remember);
                                    });
                                    ui.horizontal_top(|ui| {
                                        let w = if p.engine == MongoDB { 148. } else { 228. };
                                        field(ui, w, "用户名", &mut p.user, false);
                                        let label = if p.has_saved_password() {
                                            "密码（留空沿用）"
                                        } else {
                                            "密码"
                                        };
                                        field(ui, w, label, &mut p.password, true);
                                        if p.engine == MongoDB {
                                            field(ui, w, "认证库", &mut p.auth, false);
                                        }
                                    });
                                });
                        });
                    });
                if p.port == 0 {
                    ui.colored_label(ui.visuals().error_fg_color, "端口范围为 1 到 65535");
                } else if !self.notice.is_empty() {
                    self.profile_notice(ui);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.;
                    ui.spacing_mut().button_padding.x = 8.;
                    if ui
                        .add_enabled(!self.saving, Button::new("测试连接"))
                        .clicked()
                    {
                        let mut candidate = p.clone();
                        self.test = None;
                        self.clear_profile_notice();
                        match candidate.resolve_password(&self.list) {
                            Err(e) => self.profile_error(e),
                            Ok(()) => {
                                self.notice = "测试中…".into();
                                let query = db::catalog(&candidate);
                                self.test = Some(start(
                                    &self.rt,
                                    c,
                                    candidate,
                                    query,
                                    String::new(),
                                    db::Request::Catalog,
                                ));
                            }
                        }
                    }
                    if !self.saving
                        && self.list.iter().any(|x| x.id == p.id)
                        && ui
                            .button(if self.delete {
                                "确认删除"
                            } else {
                                "删除"
                            })
                            .clicked()
                    {
                        if self.delete {
                            self.clear_profile_notice();
                            match config::save(&mut self.list, &p, true) {
                                Ok(_) => {
                                    self.disconnect(&p.id);
                                    keep = false
                                }
                                Err(e) => self.notice = e.to_string(),
                            }
                        } else {
                            self.delete = true
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled_ui(!self.saving, |ui| primary(ui, "保存并连接"))
                            .inner
                            .clicked()
                        {
                            self.verify_save(c, &mut p)
                        }
                        if ui
                            .add_enabled(
                                !self.saving,
                                Button::new("仅保存").min_size(vec2(64., 30.)),
                            )
                            .on_hover_text(
                                "只保存本机配置，不测试连接。已连接的会话下次重连时使用新配置。",
                            )
                            .clicked()
                        {
                            self.test = None;
                            self.clear_profile_notice();
                            match self.save_only(&p) {
                                Ok(()) => keep = false,
                                Err(e) => self.profile_error(e),
                            }
                        }
                        if ui.button("取消").clicked() {
                            keep = false
                        }
                    });
                });
            });
        if keep && !modal.should_close() {
            self.draft = Some(p)
        } else {
            self.test = None
        }
    }
    fn connection_panel(&mut self, c: &Context) {
        SidePanel::left("connections")
            .default_width(278.)
            .width_range(246.0..=380.)
            .frame(
                Frame::side_top_panel(&c.style())
                    .inner_margin(14)
                    .fill(brand::canvas(c.style().visuals.dark_mode)),
            )
            .show(c, |ui| self.side(ui));
    }

    fn side(&mut self, ui: &mut Ui) {
        let c = ui.ctx().clone();
        TopBottomPanel::bottom("sidebar-actions")
            .show_separator_line(false)
            .frame(Frame::NONE)
            .show_inside(ui, |ui| {
                ui.separator();
                self.usage.show(ui);
                if let Some(menu) = &mut self.menu
                    && menu.settings(ui, &mut self.warning, self.sessions.mcp.permissions())
                {
                    self.uninstall = Some(Default::default());
                }
            });
        ui.horizontal(|ui| {
            ui.set_height(34.);
            ui.image((self.brand.mark.id(), Vec2::splat(28.)));
            ui.label(RichText::new("OCE").strong().size(16.));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        Button::new("＋ 新建连接")
                            .fill(ui.visuals().panel_fill)
                            .stroke(ui.visuals().window_stroke),
                    )
                    .clicked()
                    && !self.locked
                {
                    self.edit(Postgres.new_profile())
                }
            });
        });
        ui.add_space(10.);
        ui.label(
            RichText::new("数据库连接")
                .size(12.)
                .color(brand::muted(ui)),
        );
        self.connections(ui);
        ui.add_space(8.);
        ui.separator();
        self.favorite_sidebar(ui);
        if !self.warning.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.warning);
        }
        if let Some(p) = self.active.clone() {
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
            workspace::search(ui, &mut self.filter, browsing);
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
                            ui.painter().rect_filled(
                                rect,
                                6.,
                                brand::accent(ui).gamma_multiply(0.12),
                            );
                        } else if response.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                5.,
                                brand::accent(ui).gamma_multiply(0.09),
                            );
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
                        ui.painter().with_clip_rect(text_rect).text(
                            rect.left_center() + vec2(28., 0.),
                            Align2::LEFT_CENTER,
                            &label,
                            FontId::proportional(13.),
                            if active_table {
                                brand::accent(ui)
                            } else {
                                ui.visuals().text_color()
                            },
                        );
                        let response = if grouped {
                            response.on_hover_text(format!("{s}.{t}"))
                        } else {
                            response
                        };
                        let response = response
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(if browsing {
                                "双击切换数据库"
                            } else if p.engine == MongoDB {
                                "双击打开"
                            } else {
                                "双击打开 · 右键查看结构"
                            });
                        if !browsing && p.engine != MongoDB {
                            response.context_menu(|ui| {
                                if ui.button("查看字段").clicked() {
                                    self.open(p.clone(), None);
                                    let tab = &mut self.tabs[self.idx];
                                    tab.title = format!("{t} · 结构");
                                    tab.source = Some(item.clone());
                                    tab.sql = db::describe(&p, s, t);
                                    tab.run(&self.rt, &c);
                                    tab.record = None;
                                    ui.close_menu();
                                }
                            });
                        }
                        if response.double_clicked()
                            && (!browsing || !self.sessions.refreshing(&p.id))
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
    fn close_tabs(&mut self, action: workspace::CloseTabs) {
        use workspace::CloseTabs;
        self.activity
            .close_many(self.tabs.iter().enumerate().filter_map(|(i, t)| {
                let closing = match action {
                    CloseTabs::One(j) => i == j,
                    CloseTabs::Others(j) => i != j,
                    CloseTabs::All => true,
                };
                closing.then_some(t)
            }));
        match action {
            CloseTabs::One(i) => {
                self.tabs.remove(i);
                self.idx = workspace::after_close(self.idx, i, self.tabs.len());
            }
            CloseTabs::Others(i) => {
                self.tabs.swap(0, i);
                self.tabs.truncate(1);
                self.idx = 0;
            }
            CloseTabs::All => {
                self.tabs.clear();
                self.idx = 0;
            }
        }
    }
    fn center(&mut self, ui: &mut Ui) {
        let c = ui.ctx().clone();
        if let Some(p) = self.active.clone().filter(|p| {
            !self
                .tabs
                .get(self.idx)
                .is_some_and(|t| t.p.id == p.id && t.p.db == p.db)
        }) {
            if !self.tabs.is_empty() {
                let mut selected = None;
                let (close, _) =
                    workspace::tabs(ui, &self.tabs, &mut selected, &mut self.favorites);
                if let Some(i) = selected {
                    self.idx = i;
                    self.follow_tab(&c);
                    return;
                }
                if let Some(action) = close {
                    self.close_tabs(action);
                    c.request_repaint();
                }
                ui.separator();
            }
            ui.add_space((ui.available_height() - 145.).max(0.) * 0.4);
            ui.vertical_centered(|ui| {
                ui.add(self.brand.logo(p.engine, 42.));
                ui.add_space(6.);
                ui.heading(&p.name);
                if !p.db.is_empty() {
                    ui.label(RichText::new(&p.db).color(brand::accent(ui)));
                    ui.weak(if p.engine == MongoDB {
                        "双击左侧集合打开查询"
                    } else {
                        "双击左侧表打开查询"
                    });
                    ui.add_space(6.);
                    if primary(ui, "新建查询").clicked() {
                        self.open(p.clone(), None)
                    }
                    self.activity.history_button(ui);
                    return;
                }
                let count = self.sessions.open[&p.id].objects.len();
                if self.sessions.status(&p.id) == sessions::Status::Connecting {
                    ui.spinner();
                    ui.weak("正在加载目录…");
                } else if count == 0 {
                    ui.weak("没有可见的数据库，请检查账号权限");
                } else {
                    ui.weak(format!(
                        "共 {count} 个数据库，双击左侧库名查看{}",
                        if p.engine == MongoDB { "集合" } else { "表" }
                    ));
                }
            });
            return;
        }
        if self.tabs.is_empty() {
            ui.add_space((ui.available_height() - 295.).max(0.) * 0.43);
            ui.vertical_centered(|ui| {
                self.brand.hero(ui);
                ui.add_space(6.);
                ui.label(RichText::new("连接数据库").size(24.).strong());
                ui.label(
                    RichText::new(if self.list.is_empty() {
                        "选择数据库类型，创建第一个连接"
                    } else {
                        "从左侧打开已有连接，或选择类型新建连接"
                    })
                    .color(brand::muted(ui)),
                );
                ui.add_space(15.);
                if let Some(kind) = self.brand.choices(ui, None) {
                    if !self.locked {
                        self.edit(kind.new_profile())
                    }
                }
                if self.activity.has_history() {
                    ui.add_space(8.);
                    self.activity.history_button(ui);
                }
            });
            return;
        }
        let old_id = self.tabs[self.idx].id;
        let mut selected = Some(self.idx);
        let (close, new) = workspace::tabs(ui, &self.tabs, &mut selected, &mut self.favorites);
        self.idx = selected.unwrap();
        if new {
            let p = self.tabs[self.idx].p.clone();
            self.open(p, None)
        }
        if let Some(action) = close {
            let blocked = self.tabs.iter().enumerate().position(|(i, t)| {
                let removing = match action {
                    workspace::CloseTabs::One(j) => j == i,
                    workspace::CloseTabs::Others(j) => j != i,
                    workspace::CloseTabs::All => true,
                };
                removing && (t.edit.busy() || t.edit.dirty())
            });
            if let Some(i) = blocked {
                self.idx = i;
                if !self.tabs[i].edit.busy() {
                    self.tabs[i].edit.notice =
                        "该标签有待提交修改，请先确认写入，或刷新并放弃修改。".into();
                }
            } else {
                self.close_tabs(action);
            }
            c.request_repaint();
            if self.tabs.is_empty() {
                return;
            }
        }
        if old_id != self.tabs[self.idx].id {
            self.follow_tab(&c);
        }
        let t = &mut self.tabs[self.idx];
        let mut formatted = false;
        let execute = self.activity.open.is_none()
            && t.form.is_none()
            && t.export.is_none()
            && !self.favorites.visible()
            && self.draft.is_none()
            && !t.edit.blocking()
            && self.closing.is_none()
            && self.uninstall.is_none()
            && self.menu.as_ref().is_none_or(|m| {
                m.integration.is_none() && m.permissions.is_none() && !m.recorder.open
            })
            && self.exit == exit::Exit::Idle
            && Hotkey::Run.consume(&c);
        ui.add_space(-ui.spacing().item_spacing.y);
        let surface = workspace::surface(ui);
        // egui paints a full-width resize stroke even with the separator disabled.
        // Only the panel edge should use this style, not its controls.
        let content_style = ui.style().clone();
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.hovered.fg_stroke = Stroke::NONE;
        widgets.active.fg_stroke = Stroke::NONE;
        let card = TopBottomPanel::top("editor")
            .frame(surface)
            .resizable(true)
            .show_separator_line(false)
            .default_height(286.)
            .min_height(148.)
            .max_height(ui.available_height() - 158.)
            .show_inside(ui, |ui| {
                ui.set_style(content_style.clone());
                ui.horizontal(|ui| {
                    ui.set_height(31.);
                    ui.add(self.brand.logo(t.p.engine, 18.));
                    let mongo = t.p.engine == MongoDB;
                    let room = (ui.available_width() - if mongo { 322. } else { 254. }).max(55.);
                    workspace::connection_path(ui, &t.p, room);
                    if mongo && t.source.is_some() {
                        workspace::collection_badge(ui, &t.table);
                    } else if mongo {
                        ui.add(
                            TextEdit::singleline(&mut t.table)
                                .hint_text("集合名")
                                .desired_width(113.),
                        )
                        .on_hover_text("筛选对象 / 聚合数组");
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if t.job.is_some() {
                            if ui
                                .button("停止")
                                .on_hover_text("停止接收数据，服务端可能继续执行")
                                .clicked()
                            {
                                t.job = None;
                                t.status = "已停止接收，服务端可能仍在执行".into()
                            }
                        } else if t.edit.busy() {
                            ui.spinner();
                        } else if editor::execute_button(ui) {
                            t.run(&self.rt, &c)
                        }
                        if t.p.engine != MongoDB
                            && ui
                                .add_enabled(
                                    t.job.is_none()
                                        && !t.sql.trim().is_empty()
                                        && !template::structured(&t.sql),
                                    Button::new("格式化"),
                                )
                                .on_hover_text("格式化当前标签的 SQL，不执行查询")
                                .clicked()
                        {
                            let next = sql::format_sql(&t.sql, t.p.engine == Postgres);
                            if next != t.sql {
                                t.sql = next;
                                t.selection = (0, 0);
                                formatted = true;
                            }
                        }
                        self.activity.history_button(ui);
                    });
                });
                ui.separator();
                let editor_height = (ui.available_height() - 12.).max(1.);
                ScrollArea::vertical()
                    .id_salt(t.id)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().indent = 39.;
                        let gutter = ui.next_widget_position().x;
                        ui.indent(("source", t.id), |ui| {
                            ui.add_space(4.);
                            let highlight = ui.painter().add(Shape::Noop);
                            if t.p.engine != MongoDB {
                                t.complete.keys(ui);
                            }
                            let mut output = TextEdit::multiline(&mut t.sql)
                                .id_salt(t.id)
                                .code_editor()
                                .frame(false)
                                .desired_width(f32::INFINITY)
                                .desired_rows(1)
                                .min_size(vec2(0., editor_height))
                                .layouter(&mut editor::highlight)
                                .show(ui);
                            if t.p.engine != MongoDB {
                                let objects = self
                                    .sessions
                                    .open
                                    .get(&t.p.id)
                                    .filter(|s| s.profile.db == t.p.db)
                                    .map_or(&[][..], |s| s.objects.as_slice());
                                t.complete
                                    .show(ui, &mut output, &mut t.sql, objects, &t.grid.cols);
                            }
                            let active_row = output
                                .cursor_range
                                .filter(|_| output.response.has_focus())
                                .map(|r| r.primary.rcursor.row);
                            let mut number = 1;
                            let mut first = true;
                            for (i, row) in output.galley.rows.iter().enumerate() {
                                let y = output.galley_pos.y + row.rect.center().y;
                                let active = active_row == Some(i);
                                if active {
                                    let r = Rect::from_min_max(
                                        pos2(gutter, y - row.rect.height() * 0.5),
                                        pos2(ui.max_rect().right(), y + row.rect.height() * 0.5),
                                    );
                                    ui.painter().set(
                                        highlight,
                                        Shape::rect_filled(
                                            r,
                                            4.,
                                            brand::accent(ui).gamma_multiply(0.07),
                                        ),
                                    );
                                }
                                if first && ui.clip_rect().y_range().contains(y) {
                                    ui.painter().text(
                                        pos2(gutter + 16., y),
                                        Align2::RIGHT_CENTER,
                                        number.to_string(),
                                        FontId::monospace(12.),
                                        brand::muted(ui),
                                    );
                                }
                                first = row.ends_with_newline;
                                if first {
                                    number += 1;
                                }
                            }
                            if formatted {
                                output
                                    .state
                                    .cursor
                                    .set_char_range(Some(text::CCursorRange::one(
                                        text::CCursor::new(0),
                                    )));
                                output.state.store(ui.ctx(), output.response.id);
                                ui.scroll_to_rect(output.response.rect, Some(Align::Min));
                            } else if let Some(r) = output.cursor_range {
                                t.selection = (r.primary.ccursor.index, r.secondary.ccursor.index)
                            }
                        });
                    });
            });
        ui.set_style(content_style);
        if execute {
            t.run(&self.rt, &c)
        }
        ui.painter().rect_filled(
            Rect::from_center_size(
                card.response.rect.center_bottom() - vec2(0., 4.),
                vec2(32., 3.),
            ),
            2.,
            brand::muted(ui).gamma_multiply(0.28),
        );
        ui.add_space(10.);
        surface.show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.horizontal(|ui| {
                ui.set_height(26.);
                let (r, _) = ui.allocate_exact_size(vec2(16., 18.), Sense::hover());
                brand::table_icon(ui, r.center());
                ui.strong("查询结果");
                if t.job.is_some() {
                    ui.spinner();
                }
                if !t.status.is_empty() {
                    let color = if !t.error.is_empty() {
                        ui.visuals().error_fg_color
                    } else if t.status.ends_with(" ms") {
                        if ui.visuals().dark_mode {
                            Color32::from_rgb(132, 211, 183)
                        } else {
                            Color32::from_rgb(4, 123, 101)
                        }
                    } else {
                        brand::accent(ui)
                    };
                    Frame::new()
                        .corner_radius(8.)
                        .fill(color.gamma_multiply(0.065))
                        .inner_margin(Margin::symmetric(9, 4))
                        .show(ui, |ui| {
                            ui.label(RichText::new(&t.status).size(12.).color(color));
                        });
                }
                if t.grid.limited {
                    ui.colored_label(ui.visuals().warn_fg_color, "已截断");
                };
                t.pager(ui, &self.rt);
                if (!t.grid.cols.is_empty() || t.exporting.is_some())
                    && ui
                        .with_layout(Layout::right_to_left(Align::Center), |ui| {
                            t.edit_buttons(ui, &self.rt);
                            t.export_button(ui);
                            ui.add_enabled(!t.grid.rows.is_empty(), Button::new("复制本页"))
                                .clicked()
                        })
                        .inner
                {
                    let mut s = t.grid.cols.join("\t");
                    for i in 0..t.grid.rows.len() {
                        let row = t.edit.row(&t.grid, i);
                        s.push('\n');
                        s.push_str(
                            &row.iter()
                                .map(|v| v.as_deref().unwrap_or("NULL"))
                                .collect::<Vec<_>>()
                                .join("\t"),
                        )
                    }
                    c.copy_text(s)
                }
            });
            if !t.error.is_empty() {
                ScrollArea::vertical().show(ui, |ui| {
                    ui.colored_label(ui.visuals().error_fg_color, &t.error);
                });
                return;
            }
            let g = &t.grid;
            if g.cols.is_empty() && g.rows.is_empty() {
                if t.job.is_none() {
                    if t.status.is_empty() {
                        workspace::empty(
                            ui,
                            "等待查询",
                            &format!(
                                "{}，按 {} 执行",
                                if t.p.engine == MongoDB {
                                    "填写筛选条件或聚合管道"
                                } else {
                                    "选中语句或将光标置于语句中"
                                },
                                Hotkey::Run.label(&c)
                            ),
                        );
                    } else if t.status.ends_with(" ms") {
                        workspace::empty(ui, "执行成功", "本次操作没有返回结果集");
                    }
                }
                return;
            }
            workspace::result(ui, t);
        });
    }
}
impl eframe::App for App {
    fn clear_color(&self, visuals: &Visuals) -> [f32; 4] {
        #[cfg(feature = "mirror")]
        if self.mirror.embed_quick {
            return [0.; 4];
        }
        brand::canvas(visuals.dark_mode).to_normalized_gamma_f32()
    }

    #[cfg(feature = "mirror")]
    fn raw_input_hook(&mut self, c: &Context, input: &mut RawInput) {
        self.mirror.feed(c, input, &mut self.exit)
    }
    fn update(&mut self, c: &Context, _: &mut eframe::Frame) {
        #[cfg(feature = "mirror")]
        c.request_repaint_after(Duration::from_millis(20));
        if let Some(menu) = &mut self.menu
            && menu.recorder.recording()
        {
            menu.recorder.listen(c);
        } else {
            shortcut::map_cancel(c);
        }
        self.exit.handle_request(c);
        self.menu_events(c);
        self.poll_catalogs();
        for t in &mut self.tabs {
            t.poll_result();
        }
        self.quick_windows(c);
        if let Some(t) = self.quick.query.as_mut() {
            self.activity.collect(t);
        }
        #[cfg(feature = "mirror")]
        if self.mirror.embed_quick {
            return;
        }
        if self.menu.as_ref().is_some_and(|m| m.hidden) && self.exit == exit::Exit::Idle {
            return;
        }
        if self
            .tabs
            .get(self.idx)
            .is_none_or(|t| t.form.is_none() && t.export.is_none())
        {
            self.favorite_keys(c);
        }
        self.connection_panel(c);
        CentralPanel::default()
            .frame(
                Frame::central_panel(&c.style())
                    .inner_margin(12)
                    .fill(brand::canvas(c.style().visuals.dark_mode)),
            )
            .show(c, |ui| self.center(ui));
        for t in &mut self.tabs {
            self.activity.collect(t);
        }
        menu::fade_light(c);
        let screen = c.screen_rect();
        let pixel = 1. / c.pixels_per_point();
        c.layer_painter(LayerId::background()).hline(
            screen.x_range(),
            screen.top() + pixel * 0.5,
            Stroke::new(
                pixel,
                c.style().visuals.widgets.noninteractive.bg_stroke.color,
            ),
        );
        if self.exit == exit::Exit::Confirm {
            self.exit_dialog(c);
            return;
        }
        if let Some(menu) = &mut self.menu {
            menu.recorder.dialog(c);
        }
        self.activity_dialog(c);
        self.favorite_dialog(c);
        self.dialog(c);
        self.confirm_close(c);
        self.uninstall_dialog(c);
        if let Some(menu) = self.menu.as_mut()
            && let Some(draft) = menu.permissions.as_mut()
            && menu::permissions_dialog(c, draft, &self.sessions.mcp, &mut self.warning)
        {
            menu.permissions = None;
        }
        if let Some(menu) = self.menu.as_mut()
            && let Some(dialog) = menu.integration.as_mut()
        {
            let close = dialog.show(c);
            let registration = dialog.registration_change();
            if close {
                menu.integration = None;
            }
            if let Some(enabled) = registration {
                self.sync_mcp(enabled);
                c.request_repaint();
            }
        }
        if let Some(t) = self.tabs.get_mut(self.idx) {
            t.edit_dialog(c, &self.rt);
            t.export_dialog(c, &self.rt);
            t.parameters(c, &self.rt);
        }
    }
}

#[test]
fn single_line_text_is_centered() {
    let ctx = Context::default();
    let _ = ctx.run(RawInput::default(), |ctx| {
        CentralPanel::default().show(ctx, |ui| {
            for (text, secret) in [
                ("PostgreSQL", false),
                ("5432", false),
                ("password", true),
                ("", false),
            ] {
                let mut value = text.to_owned();
                let out = input(&mut value, 180., secret).show(ui);
                let center = out.galley_pos.y + out.galley.size().y / 2.;
                assert!((center - out.response.rect.center().y).abs() <= 1.);
            }
        });
    });
}

#[test]
fn tab_actions_keep_the_target_and_leave_connections_alone() {
    use workspace::CloseTabs;
    let c = Context::default();
    let mut app = App::new(&c);
    let p = Postgres.new_profile();
    app.active = Some(p.clone());
    for _ in 0..3 {
        app.open(p.clone(), None);
    }
    let target = app.tabs[1].id;
    app.tabs[1].sql = "SELECT 42".into();
    app.close_tabs(CloseTabs::One(0));
    assert_eq!((app.tabs.len(), app.idx), (2, 1));
    app.close_tabs(CloseTabs::Others(0));
    assert_eq!((app.tabs.len(), app.idx), (1, 0));
    assert_eq!(app.tabs[0].id, target);
    assert_eq!(app.tabs[0].sql, "SELECT 42");
    app.open(p.clone(), None);
    app.close_tabs(CloseTabs::All);
    assert!(app.tabs.is_empty());
    assert_eq!(app.idx, 0);
    assert_eq!(app.active.unwrap().id, p.id);
}

#[test]
fn disconnect_does_not_select_a_different_surviving_tab() {
    let c = Context::default();
    let mut app = App::new(&c);
    let a = Postgres.new_profile();
    let mut b = ClickHouse.new_profile();
    b.id = "second".into();
    app.open(a.clone(), None);
    app.open(b.clone(), None);
    app.open(b.clone(), None);
    app.idx = 1;
    app.active = Some(b.clone());
    let expected = app.tabs[app.idx].id;
    app.disconnect(&a.id);
    assert_eq!(app.tabs[app.idx].id, expected);
    app.disconnect(&b.id);
    assert!(app.tabs.is_empty() && app.active.is_none());
}

#[test]
fn opening_a_table_only_prepares_the_query() {
    let mut app = App::new(&Context::default());
    for engine in [Postgres, ClickHouse, MongoDB, TDengine] {
        let mut p = engine.new_profile();
        p.db = "app".into();
        app.open(p, Some(("public".into(), "devices".into())));
        let t = &app.tabs[app.idx];
        assert!(t.job.is_none() && t.status.is_empty());
        assert_eq!(t.table, "devices");
        assert!(paging::automatic(&t.p, &t.sql));
    }
}

#[test]
fn editing_saved_connection_does_not_unlock_password() {
    let ctx = Context::default();
    let mut app = App::new(&ctx);
    let mut p = Postgres.new_profile();
    p.needs_password = true;
    p.encrypted = Some(
        serde_json::from_value(serde_json::json!({
            "nonce": vec![0u8; 12], "ciphertext": []
        }))
        .unwrap(),
    );
    app.list = vec![p.clone()];
    app.edit(p);
    let _ = ctx.run(RawInput::default(), |c| app.dialog(c));
    let frame = ctx.run(RawInput::default(), |c| app.dialog(c));
    assert!(frame.shapes.iter().any(|s| {
        matches!(&s.shape, Shape::Text(t) if t.galley.text() == "密码（留空沿用）")
    }));
    assert!(app.notice.is_empty());
    assert!(app.draft.as_ref().unwrap().password.is_empty());
}

#[test]
fn saved_connection_dialog_only_offers_connection_actions() {
    let ctx = Context::default();
    let mut app = App::new(&ctx);
    let mut p = Postgres.new_profile();
    p.remember = false;
    app.list = vec![p.clone()];
    app.edit(p);
    let render = |app: &mut App| {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 600.))),
                ..Default::default()
            },
            |c| app.dialog(c),
        )
    };
    render(&mut app);
    let frame = render(&mut app);
    let labels: Vec<_> = frame
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            Shape::Text(t) => Some(t.galley.text()),
            _ => None,
        })
        .collect();
    for label in ["测试连接", "删除", "仅保存", "保存并连接"] {
        assert!(labels.contains(&label), "{label}");
    }
    assert!(!labels.iter().any(|label| label.contains("旧版密码")));
}

#[test]
fn sidebar_width_changes_only_on_drag() {
    let ctx = Context::default();
    let mut app = App::new(&ctx);
    let mut p = ClickHouse.new_profile();
    p.db = "default".into();
    app.list = vec![p.clone()];
    let render = |app: &mut App, events: Vec<Event>| {
        let mut width = 0.;
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1220., 790.))),
                events,
                ..Default::default()
            },
            |c| {
                app.connection_panel(c);
                width = c.available_rect().left();
            },
        );
        width
    };
    let button = |x, pressed| Event::PointerButton {
        pos: pos2(x, 100.),
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    assert_eq!(render(&mut app, vec![]), 278.);
    app.accept_verified(p.clone(), Grid::default());
    for _ in 0..12 {
        assert_eq!(render(&mut app, vec![]), 278.);
    }
    render(
        &mut app,
        vec![Event::PointerMoved(pos2(278., 100.)), button(278., true)],
    );
    render(&mut app, vec![Event::PointerMoved(pos2(320., 100.))]);
    assert_eq!(render(&mut app, vec![button(320., false)]), 320.);
    let mut catalog = Grid::default();
    catalog.rows = vec![vec![Some("long_database_name".repeat(8))]; 50];
    app.accept_catalog(p.clone(), true, catalog, true);
    assert_eq!(render(&mut app, vec![]), 320.);
    render(
        &mut app,
        vec![Event::PointerMoved(pos2(320., 100.)), button(320., true)],
    );
    render(&mut app, vec![Event::PointerMoved(pos2(246., 100.))]);
    assert_eq!(render(&mut app, vec![button(246., false)]), 246.);
    app.disconnect(&p.id);
    assert_eq!(render(&mut app, vec![]), 246.);
}
