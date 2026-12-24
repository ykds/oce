use super::*;
use std::cell::RefCell;

unsafe extern "C" {
    fn oce_start(callback: extern "C" fn(i32), width: f32, height: f32, full: f32) -> i32;
    fn oce_glass(rects: *const f32, count: usize, dark: bool);
    fn oce_quick_height() -> f32;
    fn oce_reduce_motion() -> bool;
    fn oce_icon(enable: bool, png: *const u8, n: usize);
    fn oce_background();
    fn oce_focus(quick: bool);
    #[cfg(target_os = "windows")]
    fn oce_tray_visible() -> bool;
    fn oce_stop();
    fn oce_forget_icon();
}

pub(super) fn glass(cards: &[[f32; 5]], dark: bool) {
    // The native window consumes the point coordinates and opacity synchronously on the UI thread.
    unsafe { oce_glass(cards.as_ptr().cast(), cards.len(), dark) }
}

pub(super) fn quick_height() -> f32 {
    unsafe { oce_quick_height() }
}

pub(super) fn reduce_motion() -> bool {
    unsafe { oce_reduce_motion() }
}

#[derive(Clone, Copy)]
pub enum Action {
    Quick,
    Main,
    Exit,
}

thread_local! {
    static HANDLER: RefCell<Option<(Context,mpsc::Sender<Action>)>> = const {RefCell::new(None)};
}

extern "C" fn notify(code: i32) {
    let action = match code {
        1 => Action::Quick,
        2 => Action::Main,
        3 => Action::Exit,
        _ => return,
    };
    HANDLER.with_borrow(|slot| {
        if let Some((ctx, tx)) = slot {
            let _ = tx.send(action);
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    });
}

pub struct Menu {
    pub rx: mpsc::Receiver<Action>,
    pub enabled: bool,
    pub recorder: shortcut::Recorder,
    pub hidden: bool,
    pub integration: Option<Integration>,
    pub permissions: Option<mcp::Permissions>,
}

impl Menu {
    // Native calls and the lifetime of this object are confined to the UI thread.
    pub fn new(c: &Context) -> Self {
        let (tx, rx) = mpsc::channel();
        HANDLER.with_borrow_mut(|slot| *slot = Some((c.clone(), tx)));
        let result =
            unsafe { oce_start(notify, quick::EDITOR.x, quick::EDITOR.y, quick::FULL_HEIGHT) };
        #[cfg(target_os = "windows")]
        if result != 0 {
            crate::windows::alert("无法启动托盘和全局快捷键服务。");
        }
        #[cfg(target_os = "macos")]
        let _ = result;
        let recorder = shortcut::Recorder::new(c);
        let enabled = config::menu_enabled();
        unsafe { oce_icon(enabled, brand::ICON.as_ptr(), brand::ICON.len()) }

        Self {
            rx,
            enabled,
            recorder,
            hidden: false,
            integration: None,
            permissions: None,
        }
    }

    pub fn uninstall(&self) {
        unsafe {
            oce_forget_icon();
        }
    }

    #[cfg(target_os = "windows")]
    pub fn can_hide(&self) -> bool {
        self.recorder.registered() || unsafe { oce_tray_visible() }
    }
    pub fn hide(&mut self) {
        self.hidden = true;
        unsafe { oce_background() }
    }

    pub fn focus(&mut self, quick: bool) {
        if !quick {
            self.hidden = false;
        }
        unsafe { oce_focus(quick) }
    }

    pub fn settings(
        &mut self,
        ui: &mut Ui,
        warning: &mut String,
        permissions: mcp::Permissions,
    ) -> bool {
        let id = ui.make_persistent_id("settings");
        let mut button = settings_button(ui, id);
        if !self.recorder.registered() {
            let ink = if ui.visuals().dark_mode {
                ui.visuals().warn_fg_color
            } else {
                Color32::from_rgb(146, 84, 15)
            };
            ui.painter().text(
                button.rect.right_center() - vec2(34., 0.),
                Align2::RIGHT_CENTER,
                "快捷键不可用",
                FontId::proportional(12.),
                ink,
            );
        }
        if button.clicked() {
            ui.memory_mut(|m| m.toggle_popup(id));
        }
        if self.recorder.recording() && !self.recorder.open && !ui.memory(|m| m.is_popup_open(id)) {
            self.recorder.cancel();
        }
        button.rect.min.y -= 6.;
        ui.visuals_mut().menu_corner_radius = CornerRadius::same(12);
        popup::popup_above_or_below_widget(
            ui,
            id,
            &button,
            AboveOrBelow::Above,
            popup::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_width(ui.available_width().max(236.));
                ui.spacing_mut().item_spacing.y = 4.;
                let summary = if permissions.writable() {
                    "可写"
                } else if permissions == mcp::Permissions::default() {
                    "只读"
                } else {
                    "自定义"
                };
                for (title, detail) in [
                    ("快捷键", "自定义"),
                    ("MCP 权限", summary),
                    ("MCP 客户端", "管理"),
                ] {
                    let (row, button) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
                    button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, title));
                    let paint = ui.painter();
                    if button.hovered() {
                        paint.rect_filled(row, 7., brand::accent(ui).gamma_multiply(0.07));
                    }
                    paint.text(
                        row.left_center() + vec2(9., 0.),
                        Align2::LEFT_CENTER,
                        title,
                        FontId::proportional(14.),
                        ui.visuals().text_color(),
                    );
                    let right = row.right_center() - vec2(14., 0.);
                    paint.text(
                        right - vec2(11., 0.),
                        Align2::RIGHT_CENTER,
                        detail,
                        FontId::proportional(13.),
                        brand::accent(ui),
                    );
                    paint.line(
                        vec![
                            right - vec2(2., 4.),
                            right + vec2(2., 0.),
                            right + vec2(-2., 4.),
                        ],
                        Stroke::new(1.4_f32, brand::accent(ui)),
                    );
                    if button.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        if title == "快捷键" {
                            if self.recorder.recording() {
                                self.recorder.cancel();
                            }
                            self.recorder.open = true;
                        } else if title == "MCP 权限" {
                            self.permissions = Some(permissions);
                        } else {
                            self.integration = Some(Integration::new());
                        }
                        ui.memory_mut(|m| m.close_popup());
                    }
                }
                ui.separator();
                appearance(ui, warning);
                ui.separator();
                let enabled = !self.enabled;
                if menu_switch(ui, self.enabled) {
                    match config::set_menu_enabled(enabled) {
                        Ok(()) => {
                            self.enabled = enabled;
                            unsafe {
                                if !enabled {
                                    oce_forget_icon();
                                }
                                oce_icon(enabled, brand::ICON.as_ptr(), brand::ICON.len())
                            }
                        }
                        Err(e) => *warning = format!("未能保存图标偏好。{e}"),
                    }
                }
                self.recorder.show(ui);
                ui.separator();
                if workspace::uninstall_button(ui) {
                    ui.memory_mut(|m| m.close_popup());
                    return true;
                }
                false
            },
        )
        .unwrap_or(false)
    }
}

fn settings_button(ui: &mut Ui, id: Id) -> Response {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "设置"));
    let open = ui.memory(|m| m.is_popup_open(id));
    let hot = open || response.hovered() || response.has_focus();
    let ink = if hot {
        brand::accent(ui)
    } else {
        brand::muted(ui)
    };
    let p = ui.painter();
    p.rect_filled(r, 8., ink.gamma_multiply(if hot { 0.14 } else { 0.06 }));
    let m = r.left_center() + vec2(19., 0.);
    let stroke = Stroke::new(1.45_f32, ink);
    // Eight rounded teeth around a hollow hub, drawn at the display scale.
    let mut rim = Vec::with_capacity(64);
    for tooth in 0..8 {
        let angle = tooth as f32 * std::f32::consts::FRAC_PI_4;
        for (offset, radius) in [
            (-0.30, 7.),
            (-0.21, 7.3),
            (-0.15, 8.9),
            (-0.10, 9.2),
            (0.10, 9.2),
            (0.15, 8.9),
            (0.21, 7.3),
            (0.30, 7.),
        ] {
            rim.push(m + Vec2::angled(angle + offset) * radius);
        }
    }
    p.add(Shape::closed_line(rim, stroke));
    p.circle_stroke(m, 3.1, stroke);
    p.text(
        m + vec2(18., 0.),
        Align2::LEFT_CENTER,
        "设置",
        FontId::proportional(14.),
        ink,
    );
    let tip = r.right_center() - vec2(17., 0.);
    let dy = if open { -2. } else { 2. };
    p.line(
        vec![tip + vec2(-4., dy), tip - vec2(0., dy), tip + vec2(4., dy)],
        stroke,
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn appearance(ui: &mut Ui, warning: &mut String) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.), Sense::hover());
    let font = FontId::proportional(14.);
    let ink = ui.visuals().text_color();
    ui.painter().text(
        row.left_center() + vec2(9., 0.),
        Align2::LEFT_CENTER,
        "外观",
        font,
        ink,
    );
    let track = Rect::from_center_size(row.right_center() - vec2(53., 0.), vec2(88., 32.));
    let dark = ui.visuals().dark_mode;
    let response = ui
        .interact(track, ui.id().with("appearance"), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, dark, "深色外观"));
    let x = response
        .interact_pointer_pos()
        .map(|pos| pos.x - track.center().x);
    let mut t = ui.ctx().animate_bool_with_time(response.id, dark, 0.18);
    if response.dragged()
        && let Some(x) = x
    {
        t = (0.5 + x / 42.).clamp(0., 1.);
    }
    let p = ui.painter();
    let muted = brand::muted(ui);
    p.rect_filled(
        track,
        16.,
        if dark {
            Color32::from_rgb(39, 43, 52)
        } else {
            Color32::from_rgb(223, 225, 232)
        },
    );
    if response.has_focus() || response.hovered() {
        p.rect_stroke(
            track,
            16.,
            Stroke::new(1_f32, brand::accent(ui).gamma_multiply(0.45)),
            StrokeKind::Inside,
        );
    }
    let thumb = Rect::from_center_size(track.center() + vec2(42. * (t - 0.5), 0.), vec2(40., 26.));
    p.add(brand::shadow(dark, 1, 7, 19).as_shape(thumb, 13.));
    p.rect_filled(
        thumb,
        13.,
        if dark {
            Color32::from_rgb(75, 84, 108)
        } else {
            Color32::WHITE
        },
    );
    let sun = track.center() - vec2(21., 0.);
    let gold = Color32::from_rgb(189, 109, 8).lerp_to_gamma(muted, t);
    p.circle_stroke(sun, 3.6, Stroke::new(1.6_f32, gold));
    for i in 0..8 {
        let d = Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
        p.line_segment([sun + d * 6., sun + d * 7.7], Stroke::new(1.5_f32, gold));
    }
    let moon = track.center() + vec2(21., 0.);
    let moon_color = muted.lerp_to_gamma(Color32::from_rgb(211, 222, 255), t);
    // Draw the two arcs separately to avoid miter spikes at the crescent tips.
    let half_angle = (4. * std::f32::consts::SQRT_2 / 14.).acos();
    let axis = std::f32::consts::FRAC_PI_4;
    for (origin, sweep) in [
        (moon, std::f32::consts::PI - half_angle),
        (moon + vec2(4., -4.), half_angle),
    ] {
        p.line(
            (0..=24)
                .map(|i| origin + Vec2::angled(3. * axis + sweep * (i as f32 / 12. - 1.)) * 7.)
                .collect(),
            Stroke::new(1.6_f32, moon_color),
        );
    }
    if response.drag_stopped() || response.clicked() {
        let next = x.map_or(!dark, |x| x >= 0.);
        if next != dark {
            let theme = if next { Theme::Dark } else { Theme::Light };
            apply_theme(ui.ctx(), theme);
            if !next && !reduce_motion() {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(Id::new("light-transition"), Instant::now()));
            }
            ui.ctx().request_discard("theme changed");
            if let Err(e) = config::save_theme(theme) {
                *warning = format!("外观偏好未能保存。{e}");
            }
        }
    }
}

fn menu_switch(ui: &mut Ui, enabled: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
    let label = if cfg!(target_os = "windows") {
        "在系统托盘显示 OCE"
    } else {
        "在菜单栏显示 OCE"
    };
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, enabled, label));
    let t = ui.ctx().animate_bool_with_time(resp.id, enabled, 0.13);
    let p = ui.painter();
    if resp.hovered() || resp.has_focus() {
        p.rect_filled(r, 7., brand::accent(ui).gamma_multiply(0.08));
    }
    p.text(
        r.left_center() + vec2(9., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.),
        ui.visuals().text_color(),
    );
    let center = r.right_center() - vec2(26., 0.);
    let fill = brand::muted(ui).gamma_multiply(0.35).lerp_to_gamma(BLUE, t);
    p.rect_filled(Rect::from_center_size(center, vec2(34., 20.)), 10., fill);
    p.circle_filled(center + vec2(14. * t - 7., 0.), 8., Color32::WHITE);
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(if cfg!(target_os = "windows") {
            "左键打开快捷查询，右键打开菜单"
        } else {
            "也可在系统设置 → 菜单栏 → 允许在菜单栏显示中管理"
        })
        .clicked()
}

impl Drop for Menu {
    fn drop(&mut self) {
        HANDLER.with_borrow_mut(|slot| *slot = None);
        unsafe { oce_stop() }
    }
}

pub fn fade_light(c: &Context) {
    let id = Id::new("light-transition");
    let Some(start) = c.data(|d| d.get_temp::<Instant>(id)) else {
        return;
    };
    let t = start.elapsed().as_secs_f32() / 0.32;
    if t >= 1. || c.style().visuals.dark_mode {
        c.data_mut(|d| d.remove::<Instant>(id));
        return;
    }
    let opacity = 0.82 * (1. - t * t * (3. - 2. * t));
    c.layer_painter(LayerId::new(Order::Tooltip, id))
        .rect_filled(
            c.screen_rect(),
            0.,
            Color32::from_black_alpha((255. * opacity) as u8),
        );
    c.request_repaint();
}

mod integration;
pub use integration::Integration;

pub fn permissions_dialog(
    c: &Context,
    draft: &mut mcp::Permissions,
    bridge: &mcp::Bridge,
    warning: &mut String,
) -> bool {
    let modal = Modal::new(Id::new("mcp-permissions"))
        .frame(
            Frame::window(&c.style())
                .inner_margin(22)
                .corner_radius(15.),
        )
        .show(c, |ui| {
            ui.set_width(450.);
            ui.spacing_mut().item_spacing.y = 10.;
            let muted = brand::muted(ui);

            ui.horizontal(|ui| {
                ui.label(RichText::new("MCP 权限").size(19.).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("恢复默认").clicked() {
                        *draft = Default::default();
                    }
                });
            });
            ui.label(
                RichText::new("应用于所有 MCP 客户端和共享数据库，不影响手动查询。")
                    .size(13.)
                    .color(muted),
            );
            permission_group(ui, draft, true);
            permission_group(ui, draft, false);
            ui.horizontal(|ui| {
                ui.colored_label(
                    if draft.writable() {
                        ui.visuals().warn_fg_color
                    } else {
                        muted
                    },
                    if draft.writable() {
                        "允许写入，操作可能无法撤销"
                    } else {
                        "写入已禁用"
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if draft.writable() {
                        "保存并允许写入"
                    } else {
                        "保存权限"
                    };
                    if primary(ui, label).clicked() {
                        if let Err(e) = bridge.save_permissions(*draft) {
                            *warning = format!("权限未保存。{e}");
                        }
                        return true;
                    }
                    ui.button("取消").clicked()
                })
                .inner
            })
            .inner
        });
    modal.inner || modal.should_close()
}

fn permission_group(ui: &mut Ui, draft: &mut mcp::Permissions, read: bool) {
    let accent = brand::accent(ui);
    let muted = brand::muted(ui);

    let tone = if read {
        accent
    } else if ui.visuals().dark_mode {
        Color32::from_rgb(232, 191, 131)
    } else {
        Color32::from_rgb(157, 101, 21)
    };
    Frame::new()
        .inner_margin(14)
        .corner_radius(11.)
        .fill(tone.gamma_multiply(0.075))
        .show(ui, |ui| {
            ui.set_width(422.);
            let title = if read { "读取" } else { "写入" };
            ui.label(RichText::new(title).color(tone).strong());
            eframe::egui::Grid::new(("operations", read))
                .num_columns(3)
                .min_col_width(129.)
                .spacing(vec2(10., 12.))
                .show(ui, |ui| {
                    if read {
                        ui.checkbox(&mut draft.connections, "连接列表");
                        ui.checkbox(&mut draft.tables, "表目录");
                        ui.checkbox(&mut draft.describe, "字段详情");
                        ui.end_row();
                        if ui.checkbox(&mut draft.query, "查询  Query").changed() && !draft.query {
                            draft.batch = false;
                        }
                        ui.add_enabled(draft.query, Checkbox::new(&mut draft.batch, "批量查询"))
                            .on_disabled_hover_text("请先开启查询");
                    } else {
                        ui.checkbox(&mut draft.insert, "新增  Insert");
                        ui.checkbox(&mut draft.update, "更新  Update");
                        ui.checkbox(&mut draft.delete, "删除  Delete");
                    }
                });
            if !read {
                let note = "SQL 更新和删除影响所有匹配行，MongoDB 仅操作一条。\nTDengine 写入相同时间戳时可能覆盖原记录。";
                ui.label(RichText::new(note).size(12.).color(muted));
            }
        });
}
