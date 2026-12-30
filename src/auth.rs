use super::*;

pub struct AuthRequired;
impl std::fmt::Display for AuthRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("需要密码或密码不正确")
    }
}
impl std::fmt::Debug for AuthRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for AuthRequired {}

pub fn authentication_error(error: &anyhow::Error) -> bool {
    if error.is::<AuthRequired>() {
        return true;
    }
    if let Some(pg) = error.downcast_ref::<tokio_postgres::Error>() {
        if let Some(code) = pg.code() {
            return code.code() == "28P01";
        }
        return error.chain().any(|e| e.to_string() == "password missing");
    }
    if let Some(mongo) = error.downcast_ref::<mongodb::error::Error>() {
        use mongodb::error::ErrorKind;
        return match mongo.kind.as_ref() {
            ErrorKind::Authentication { .. } => true,
            ErrorKind::Command(e) => e.code == 18,
            _ => false,
        };
    }
    if let Some(td) = error.downcast_ref::<taos::Error>() {
        let msg = td.to_string().to_lowercase();
        return [
            "authentication fail",
            "invalid password",
            "incorrect password",
            "password can not be empty",
        ]
        .iter()
        .any(|v| msg.contains(v));
    }
    false
}
pub enum Failure {
    Authentication,
    Other(String),
}
impl From<&str> for Failure {
    fn from(s: &str) -> Self {
        Self::Other(s.into())
    }
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Authentication => write!(f, "{AuthRequired}"),
            Self::Other(msg) => f.write_str(msg),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Login {
    Normal,
    Temporary,
}

fn mode_picker(ui: &mut Ui, remember: &mut bool) {
    ui.checkbox(remember, "在本机记住密码")
        .on_hover_text(format!(
            "本机加密保存。新主密钥存入 {}。已有本地密钥可在 MCP 客户端管理中迁移。",
            crate::local_password::VAULT_NAME
        ));
}
pub fn picker(ui: &mut Ui, remember: &mut bool) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        mode_picker(ui, remember)
    });
}
fn password_eye(ui: &mut Ui, center: Pos2, visible: bool) -> Response {
    let rect = Rect::from_center_size(center, vec2(32., 32.));
    let label = if visible {
        "隐藏密码"
    } else {
        "显示密码"
    };
    let r = ui
        .interact(rect, Id::new("password-eye"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label);
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let color = if visible || r.hovered() || r.has_focus() {
        brand::accent(ui)
    } else {
        brand::muted(ui)
    };
    let painter = ui.painter();
    if r.hovered() || r.has_focus() {
        painter.rect_filled(rect.shrink(3.), 6., color.gamma_multiply(0.09));
    }
    let stroke = Stroke::new(1.45_f32, color);
    for h in [-7.5, 7.5] {
        painter.add(epaint::CubicBezierShape::from_points_stroke(
            [
                center - vec2(9., 0.),
                center + vec2(-4.5, h),
                center + vec2(4.5, h),
                center + vec2(9., 0.),
            ],
            false,
            Color32::TRANSPARENT,
            stroke,
        ));
    }
    painter.circle_stroke(center, 2.4, stroke);
    if !visible {
        painter.line_segment([center - vec2(7., 7.), center + vec2(7., 7.)], stroke);
    }
    r
}

impl App {
    pub(super) fn clear_profile_notice(&mut self) {
        self.password_preview = None;
        self.notice.clear();
    }
    pub(super) fn profile_error(&mut self, error: anyhow::Error) {
        self.notice = error.to_string();
    }

    pub(super) fn password_field(&mut self, ui: &mut Ui, width: f32, p: &mut Profile) -> Response {
        let saved = self.login.is_none() && p.has_saved_password();
        let visible = self.password_preview.is_some();
        let mut render_plain = |ui: &Ui, text: &str, _: f32| {
            ui.painter().layout_no_wrap(
                text.to_owned(),
                TextStyle::Body.resolve(ui.style()),
                ui.visuals().text_color(),
            )
        };
        // Only override painting. Password mode keeps clipboard copying disabled,
        // and the separate preview leaves the draft untouched until an edit.
        let buffer = if saved && let Some(value) = &mut self.password_preview {
            &mut **value
        } else {
            &mut p.password
        };
        let mut editor = input(buffer, width - 34., true);
        if visible {
            editor = editor.layouter(&mut render_plain);
        } else {
            editor = editor.font(TextStyle::Monospace);
            if saved {
                editor = editor.hint_text(
                    RichText::new("••••••••")
                        .monospace()
                        .color(ui.visuals().text_color()),
                );
            }
        }
        let response = framed_input(ui, width, "密码", editor, true);
        if response.changed() && visible {
            if saved && let Some(value) = &mut self.password_preview {
                p.password = std::mem::take(&mut **value);
            }
            if p.password.is_empty() {
                self.password_preview = None;
            }
        }
        let center = response.rect.right_center() + vec2(INPUT_PADDING.right as f32 + 16., 0.);
        if password_eye(ui, center, visible).clicked() {
            if visible {
                self.password_preview = None;
            } else if saved {
                let mut candidate = p.clone();
                match candidate.resolve_password(&self.list) {
                    Ok(()) => {
                        self.password_preview = Some(zeroize::Zeroizing::new(candidate.password))
                    }
                    Err(_) => {
                        self.notice = "无法读取已保存的密码，可重新输入。原密码已保留。".into()
                    }
                }
            } else {
                self.password_preview = Some(Default::default());
            }
            ui.ctx().request_repaint();
        }
        response
    }

    pub(super) fn profile_notice(&mut self, ui: &mut Ui) {
        ScrollArea::vertical().max_height(42.).show(ui, |ui| {
            ui.label(&self.notice);
        });
    }
    pub fn prompt(&mut self, mut p: Profile, login: Login, message: &str) {
        self.clear_profile_notice();
        p.password = String::new();
        if login == Login::Temporary {
            p.remember = false;
        }
        self.login = Some(login);
        self.focus_password = true;
        self.test = None;
        self.saving = false;
        self.notice = message.into();
        self.draft = Some(p)
    }
    pub fn verify_save(&mut self, c: &Context, p: &mut Profile) {
        if self.saving {
            return;
        }
        self.test = None;
        self.clear_profile_notice();
        if let Err(e) = p.validate() {
            self.notice = e.to_string();
            return;
        }
        if self.login.is_none()
            && let Err(e) = p.resolve_password(&self.list)
        {
            self.profile_error(e);
            return;
        }
        self.notice = "正在验证连接…".into();
        self.saving = true;
        let (sql, request) = db::verification(p);
        self.test = Some(start(&self.rt, c, p.clone(), sql, String::new(), request));
    }
    pub fn commit_verified(&mut self, c: &Context, p: &Profile, grid: Grid) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self
                .tabs
                .iter()
                .chain(self.quick.tab())
                .any(|t| t.p.id == p.id && (t.edit.busy() || t.edit.dirty())),
            "该连接有待提交修改，请先确认写入或刷新放弃修改"
        );
        // Saving with remember=false would delete the existing ciphertext.
        if self.login != Some(Login::Temporary) || (p.remember && !p.password.is_empty()) {
            let mut verified = p.clone();
            verified.needs_password = !p.password.is_empty();
            config::save_verified(&mut self.list, &verified)?;
        }
        for tab in &mut self.tabs {
            if tab.p.id == p.id {
                let db = tab.p.db.clone();
                tab.p = p.clone();
                tab.p.db = db;
                tab.clear_result();
                tab.job = None;
                tab.status.clear();
                tab.error.clear();
            }
        }
        if p.engine == TDengine {
            self.sessions.cancel_catalog(&p.id);
            self.quick.reconnect(p);
            self.accept_td_probe(c, p.clone(), true);
        } else {
            self.accept_verified(p.clone(), grid);
        }
        Ok(())
    }
    pub fn password_dialog(&mut self, c: &Context, p: &mut Profile) -> bool {
        let mut keep = true;
        let modal = Modal::new(Id::new("login"))
            .frame(
                Frame::window(&c.style())
                    .inner_margin(22)
                    .corner_radius(12.),
            )
            .show(c, |ui| {
                ui.set_width(360.);
                ui.horizontal(|ui| {
                    ui.add(self.brand.logo(p.engine, 24.));
                    ui.heading("连接数据库");
                });
                ui.strong(&p.name);
                ui.label(
                    RichText::new(format!(
                        "{}@{}  /  {}",
                        p.user,
                        p.addresses(),
                        if p.db.is_empty() {
                            "所有数据库"
                        } else {
                            &p.db
                        }
                    ))
                    .color(brand::muted(ui)),
                );
                ui.add_space(4.);
                let mut enter = false;
                ui.add_enabled_ui(!self.saving, |ui| {
                    let response = self.password_field(ui, 360., p);
                    if self.focus_password {
                        response.request_focus();
                        self.focus_password = false;
                    }
                    enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if self.login == Some(Login::Temporary) {
                        ui.checkbox(&mut p.remember, "验证成功后记住密码");
                        ui.weak("不勾选则仅本次使用，保留原密码。");
                    } else {
                        mode_picker(ui, &mut p.remember);
                    }
                });
                if !self.notice.is_empty() {
                    self.profile_notice(ui);
                }
                ui.separator();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(!self.saving, |ui| primary(ui, "连接"))
                        .inner
                        .clicked()
                        || enter
                    {
                        self.verify_save(c, p)
                    }
                    if ui.button("取消").clicked() {
                        keep = false
                    }
                });
            });
        keep && !modal.should_close()
    }
}
