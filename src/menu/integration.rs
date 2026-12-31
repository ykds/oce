use super::*;
use mcp::install::{self, Status::*, Target};

struct Row {
    target: Target,
    selected: bool,
    error: Option<String>,
}
impl Row {
    fn registered(&self) -> bool {
        self.target
            .registration
            .as_ref()
            .is_ok_and(|r| r.state == Installed)
    }
    fn changed(&self) -> bool {
        self.selected != self.registered()
    }
    fn apply(&mut self) -> anyhow::Result<()> {
        if self.changed()
            && let Ok(reg) = &mut self.target.registration
        {
            reg.apply(!self.selected)?;
        }
        Ok(())
    }
    fn draw(&mut self, ui: &mut Ui) {
        let t = &self.target;
        let status = t.registration.as_ref().ok().map(|r| &r.state);
        let changeable = self.registered()
            || (t.detected && matches!(status, Some(Available | Disabled | Moved(_))));
        let (r, resp) = ui.allocate_exact_size(
            vec2(ui.available_width(), 39.),
            if changeable {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let muted = brand::muted(ui);
        let ink = ui.visuals().text_color();
        let accent = brand::accent(ui);
        let green = if ui.visuals().dark_mode {
            Color32::from_rgb(132, 211, 183)
        } else {
            Color32::from_rgb(4, 123, 101)
        };
        let p = ui.painter();
        if changeable && resp.clicked() {
            self.selected = !self.selected;
            self.error = None;
        }
        resp.widget_info(|| {
            WidgetInfo::selected(
                WidgetType::Checkbox,
                changeable,
                self.selected,
                t.agent.name(),
            )
        });
        let changed = self.changed();
        if changed || (changeable && resp.hovered()) {
            p.rect_filled(
                r,
                7.,
                accent.gamma_multiply(if changed { 0.09 } else { 0.05 }),
            );
        }
        let left = r.left_center();
        let mid = left + vec2(19., 0.);
        draw_check(p, mid, self.selected, changeable, muted);
        p.text(
            left + vec2(39., 0.),
            Align2::LEFT_CENTER,
            t.agent.name(),
            FontId::proportional(14.),
            if changeable { ink } else { muted },
        );
        let dot = left + vec2(211., 0.);
        p.circle_filled(
            dot,
            3.,
            if t.detected {
                green
            } else {
                muted.gamma_multiply(0.35)
            },
        );
        p.text(
            dot + vec2(10., 0.),
            Align2::LEFT_CENTER,
            if t.detected {
                "已检测"
            } else {
                "未检测到"
            },
            FontId::proportional(12.),
            muted,
        );
        let (text, color) = match status {
            _ if self.error.is_some() => ("更改失败", ui.visuals().error_fg_color),
            None => ("配置异常", ui.visuals().warn_fg_color),
            Some(Conflict) => ("同名冲突", ui.visuals().warn_fg_color),
            Some(Installed) if changed => ("待移除", ui.visuals().warn_fg_color),
            Some(Installed) => ("已注册", green),
            Some(Disabled) if changed => ("待启用", accent),
            Some(Disabled) => ("已停用", muted),
            Some(Moved(_)) if changed => ("待更新路径", accent),
            Some(Moved(_)) => ("其他副本", muted),
            _ if changed => ("待安装", accent),
            _ => ("未注册", muted),
        };
        p.text(
            r.right_center() - vec2(12., 0.),
            Align2::RIGHT_CENTER,
            text,
            FontId::proportional(13.),
            color,
        );
        let mut tip = format!("MCP  {}", t.file.display());
        if t.agent == install::Agent::AgyCli {
            tip.push_str("\n与 Antigravity 桌面版共用 MCP 配置。");
        }
        if let Some(error) = &self.error {
            tip.push_str(&format!("\n{error}"))
        } else if let Err(e) = &t.registration {
            tip.push_str(&format!("\n{e}"))
        } else if let Some(Moved(path)) = status {
            tip.push_str(&format!("\n将替换原路径 {path}"))
        } else if !t.detected {
            tip.push_str("\n未找到应用或命令行程序，安装后请刷新。")
        }
        resp.on_hover_cursor(if changeable {
            CursorIcon::PointingHand
        } else {
            CursorIcon::Default
        })
        .on_hover_text(tip);
    }
}
pub(super) fn draw_check(p: &Painter, mid: Pos2, selected: bool, changeable: bool, muted: Color32) {
    let check = Rect::from_center_size(mid, Vec2::splat(16.));
    if selected {
        p.rect_filled(check, 5., BLUE);
        p.line(
            vec![
                mid + vec2(-4., 0.),
                mid + vec2(-1., 3.),
                mid + vec2(4., -3.),
            ],
            Stroke::new(1.8_f32, Color32::WHITE),
        );
    } else {
        p.rect_stroke(
            check,
            5.,
            Stroke::new(
                1.2_f32,
                muted.gamma_multiply(if changeable { 0.64 } else { 0.19 }),
            ),
            StrokeKind::Inside,
        );
    }
}

fn details(ui: &mut Ui) {
    let button = ui
        .add(Button::new(RichText::new("查看说明").size(12.).color(brand::accent(ui))).frame(false))
        .on_hover_cursor(CursorIcon::PointingHand);
    let id = button.id.with("details");
    if button.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    popup::popup_below_widget(
        ui,
        id,
        &button,
        popup::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_width(302.);
            ui.spacing_mut().item_spacing.y = 4.;
            for (heading, body) in [
                (
                    "注册与共享",
                    "勾选客户端以注册，取消勾选以移除。读写范围可在「MCP 权限」中调整。",
                ),
                (
                    "AGY CLI",
                    "与 Antigravity 桌面版共用 MCP 配置，注册和移除会同时影响两端。",
                ),
            ] {
                ui.add_space(5.);
                ui.label(RichText::new(heading).strong().size(13.));
                ui.label(RichText::new(body).size(12.).color(brand::muted(ui)));
            }
            ui.add_space(5.);
        },
    );
}

pub struct Integration {
    rows: Vec<Row>,
    message: String,
    sync: bool,
    credentials: Credentials,
}
impl Integration {
    pub(super) fn new() -> Self {
        match install::scan() {
            Ok(targets) => {
                let mut rows: Vec<_> = targets
                    .into_iter()
                    .map(|target| {
                        let mut row = Row {
                            target,
                            selected: false,
                            error: None,
                        };
                        row.selected = row.registered();
                        row
                    })
                    .collect();
                rows.sort_by_key(|r| !r.target.detected);
                Self {
                    rows,
                    sync: true,
                    credentials: Credentials::new(),
                    message: String::new(),
                }
            }
            Err(e) => Self {
                rows: Vec::new(),
                sync: true,
                credentials: Credentials::new(),
                message: e.to_string(),
            },
        }
    }
    pub fn registration_change(&mut self) -> Option<bool> {
        std::mem::take(&mut self.sync).then(|| {
            self.rows
                .iter()
                .any(|row| row.target.can_share() && row.registered())
        })
    }
    fn apply(&mut self) {
        self.sync = true;
        let mut failed = 0;
        for row in &mut self.rows {
            if row.changed() {
                row.error = row.apply().err().map(|e| e.to_string());
                failed += usize::from(row.error.is_some());
            }
        }
        self.message = if failed == 0 {
            "已保存，请重启有变更的客户端。".into()
        } else {
            format!("{failed} 项失败，悬停查看原因。")
        };
    }
    pub fn show(&mut self, c: &Context) -> bool {
        let frame = Frame::window(&c.style())
            .inner_margin(21)
            .corner_radius(15.);
        let modal = Modal::new(Id::new("mcp-clients"))
            .frame(frame)
            .show(c, |ui| self.contents(ui));
        modal.inner || modal.should_close()
    }
    fn contents(&mut self, ui: &mut Ui) -> bool {
        ui.set_width(462.);
        let muted = brand::muted(ui);
        let count = self.rows.iter().filter(|r| r.changed()).count();
        ui.horizontal(|ui| {
            ui.label(RichText::new("MCP 客户端").strong().size(19.));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(count == 0, Button::new("重新检测"))
                    .clicked()
                {
                    *self = Self::new();
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("注册后，自动共享每个连接的当前数据库。")
                    .size(13.)
                    .color(muted),
            );
            details(ui);
        });
        ui.add_space(10.);
        ui.spacing_mut().item_spacing.y = 2.;
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.), Sense::hover());
        for (offset, text) in [(12., "客户端"), (207., "检测")] {
            ui.painter().text(
                head.left_center() + vec2(offset, 0.),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(12.),
                muted,
            );
        }
        ui.painter().text(
            head.right_center() - vec2(12., 0.),
            Align2::RIGHT_CENTER,
            "MCP 注册",
            FontId::proportional(12.),
            muted,
        );
        ui.painter().hline(
            head.x_range(),
            head.bottom(),
            Stroke::new(1_f32, muted.gamma_multiply(0.18)),
        );
        let max = (ui.ctx().screen_rect().height() - 290.).clamp(45., 320.);
        ScrollArea::vertical().max_height(max).show(ui, |ui| {
            for row in &mut self.rows {
                let was = row.selected;
                row.draw(ui);
                if row.selected != was {
                    self.message.clear()
                }
            }
        });
        if self.credentials.pending() || !self.credentials.message.is_empty() {
            ui.add_space(8.);
            ui.separator();
            ui.add_enabled_ui(count == 0, |ui| self.credentials.show(ui))
                .response
                .on_disabled_hover_text("请先处理待更改项");
        }
        ui.add_space(14.);
        ui.horizontal(|ui| {
            ui.set_min_height(30.);
            let msg = if !self.message.is_empty() {
                self.message.clone()
            } else if count > 0 {
                format!("待更改 {count} 项")
            } else {
                format!(
                    "已检测到 {} 个客户端",
                    self.rows.iter().filter(|r| r.target.detected).count()
                )
            };
            let tint = if count > 0 { brand::accent(ui) } else { muted };
            ui.allocate_ui_with_layout(
                vec2(ui.available_width() - 180., 30.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.label(RichText::new(msg).size(13.).color(tint));
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if count == 0 {
                    return primary(ui, "完成").clicked();
                }
                if primary(ui, "应用更改").clicked() {
                    self.apply()
                }
                ui.button("取消").clicked()
            })
            .inner
        })
        .inner
    }
}

use crate::local_password::{self, Mode, VAULT_NAME};
use install::Agent;

#[derive(Clone, Copy)]
enum Change {
    Migrate,
    Restore(Agent),
}

struct Credentials {
    mode: Result<Mode, String>,
    confirmation: Option<Change>,
    message: String,
    available: Vec<(Agent, Result<(), String>)>,
}

impl Credentials {
    fn new() -> Self {
        let available = [Agent::Codex, Agent::ClaudeCode, Agent::AgyCli]
            .into_iter()
            .filter_map(|agent| {
                let state = install::LegacyGuard::new(agent)
                    .and_then(|g| g.can_restore())
                    .map_err(|e| e.to_string());
                match state {
                    Ok(false) => None,
                    other => Some((agent, other.map(|_| ()))),
                }
            })
            .collect();
        Self {
            mode: local_password::mode().map_err(|e| e.to_string()),
            confirmation: None,
            message: String::new(),
            available,
        }
    }

    fn apply(change: Change) -> anyhow::Result<String> {
        match change {
            Change::Migrate => {
                local_password::migrate_local()?;
                Ok("主密钥已迁移，客户端权限保持原样。".into())
            }
            Change::Restore(agent) => {
                local_password::verify_protected()?;
                let guard = install::LegacyGuard::new(agent)?;
                anyhow::ensure!(guard.can_restore()?, "未找到仍匹配的 OCE 规则");
                guard.restore()?;
                Ok(format!("已撤回 OCE 添加的规则，请重启 {}。", agent.name()))
            }
        }
    }

    fn pending(&self) -> bool {
        !matches!(self.mode, Ok(Mode::Empty | Mode::Keychain)) || !self.available.is_empty()
    }

    fn show(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 6.;
        if let Some(change) = self.confirmation {
            let action = match change {
                Change::Migrate => {
                    ui.label(format!("将本机所有连接共用的主密钥移入 {VAULT_NAME}？"));
                    ui.label("成功后 password.key 只保存索引。旧版 OCE 将无法读取这些密码。请先关闭其他副本。");
                    #[cfg(target_os = "macos")]
                    ui.label("重新签名或更新后可能需要再次授权。");
                    "确认迁移"
                }
                Change::Restore(agent) => {
                    ui.label(format!("撤回 OCE 为 {} 添加的目录保护规则？", agent.name()));
                    ui.label("MCP 注册和数据库权限不变。该客户端可能读取连接信息、收藏和查询历史。不会更改主密钥。");
                    "确认撤回"
                }
            };
            ui.horizontal(|ui| {
                if ui.button("取消").clicked() {
                    self.confirmation = None;
                }
                if ui.button(action).clicked() {
                    let result = Self::apply(change);
                    *self = Self::new();
                    self.message = result.unwrap_or_else(|e| format!("操作未完成。{e}"));
                }
            });
            return;
        }
        match &self.mode {
            Ok(Mode::Empty | Mode::Keychain) => {}
            Ok(Mode::File) => {
                ui.label(format!("主密钥仍保存在本地文件，建议迁移到 {VAULT_NAME}。"));
                if ui
                    .button(if cfg!(target_os = "windows") {
                        "迁移到凭据管理器…"
                    } else {
                        "迁移到钥匙串…"
                    })
                    .clicked()
                {
                    self.confirmation = Some(Change::Migrate);
                }
            }
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        }
        if !self.available.is_empty() {
            ui.strong("撤回旧版目录保护");
            ui.weak(if matches!(self.mode, Ok(Mode::File)) {
                "请先迁移本地密钥，再撤回旧规则。"
            } else {
                "只撤回旧版 OCE 添加且仍匹配的规则。"
            });
        }
        for (agent, state) in &self.available {
            ui.horizontal(|ui| {
                ui.label(agent.name());
                match state {
                    Ok(()) => {
                        if ui
                            .add_enabled(
                                matches!(self.mode, Ok(Mode::Keychain | Mode::Empty)),
                                Button::new("撤回目录保护…"),
                            )
                            .clicked()
                        {
                            self.confirmation = Some(Change::Restore(*agent));
                        }
                    }
                    Err(e) => {
                        ui.colored_label(ui.visuals().warn_fg_color, e);
                    }
                }
            });
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unresolved_legacy_items_need_attention() {
        let mut panel = Credentials {
            mode: Ok(Mode::Empty),
            available: vec![],
            confirmation: None,
            message: String::new(),
        };
        assert!(!panel.pending());
        panel.mode = Ok(Mode::File);
        assert!(panel.pending());
        panel.mode = Ok(Mode::Keychain);
        assert!(!panel.pending());
        panel.available.push((Agent::Codex, Ok(())));
        assert!(panel.pending());
        panel.available.clear();
        assert!(!panel.pending());
        panel.mode = Err("索引损坏".into());
        assert!(panel.pending());
    }

    #[test]
    fn registration_only_shows_mcp_controls() {
        let ctx = Context::default();
        let mut panel = Integration::new();
        panel.credentials.mode = Ok(Mode::Keychain);
        panel.credentials.available.clear();
        let output = ctx.run(Default::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                panel.contents(ui);
            });
        });
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some(t.galley.text()),
                _ => None,
            })
            .collect();
        assert!(labels.contains(&"MCP 注册"));
        assert!(!labels.contains(&"凭据管理"));
        assert!(!labels.iter().any(|s| s.contains("保护")));
    }
}
