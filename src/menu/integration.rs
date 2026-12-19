use super::*;
use mcp::install::{self, Coverage, GuardStatus, Status::*, Target};

struct Row {
    target: Target,
    selected: bool,
    protected: Result<GuardStatus, String>,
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
    fn migrate(&self) -> bool {
        self.protected.as_ref().is_ok_and(|state| state.migration)
    }
    fn pending(&self, protect: bool) -> bool {
        self.changed()
            || (protect
                && (self.migrate()
                    || (self.selected
                        && self.target.detected
                        && self.protected.as_ref().is_ok_and(|state| state.pending))))
    }
    fn apply(&mut self, protect: bool) -> anyhow::Result<()> {
        if protect && (self.selected || self.migrate()) {
            let guard = install::Guard::new(self.target.agent)?;
            guard.apply(false)?;
            self.protected = guard.status().map_err(|e| e.to_string());
            anyhow::ensure!(
                self.protected.as_ref().is_ok_and(|s| !s.pending),
                "请重新检测目录规则"
            );
        }
        if self.changed()
            && let Ok(reg) = &mut self.target.registration
        {
            reg.apply(!self.selected)?;
        }
        Ok(())
    }
    fn draw(&mut self, ui: &mut Ui, protect: bool) {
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
        let dot = left + vec2(161., 0.);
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
        let (label, tint) = match &self.protected {
            Ok(s) if s.migration => ("待恢复", accent),
            Ok(s) if s.coverage == Coverage::Unavailable && t.detected => {
                ("未覆盖", ui.visuals().warn_fg_color)
            }
            Ok(s) if !s.pending && s.coverage == Coverage::Partial => {
                ("部分保护", ui.visuals().warn_fg_color)
            }
            Ok(s) if !s.pending => ("已配置", green),
            Err(_) if t.detected => ("需检查", ui.visuals().warn_fg_color),
            _ if self.selected && protect && t.detected => ("待保护", accent),
            _ if self.registered() => ("未配置", ui.visuals().warn_fg_color),
            _ => ("—", muted),
        };
        p.text(
            left + vec2(274., 0.),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.),
            tint,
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
        if let Ok(guard) = install::Guard::new(t.agent) {
            tip.push_str(&format!("\n保护  {}", guard.path().display()));
        }
        if let Ok(s) = &self.protected {
            if s.migration {
                tip.push_str("\n将撤回旧版 OCE 添加的全局设置，保留用户设置。");
            }
            match s.coverage {
                Coverage::Unavailable => {
                    tip.push_str("\n当前权限模式无法单独追加目录规则，保持原设置。")
                }
                Coverage::Partial => {
                    tip.push_str("\n文件工具受到限制，沙箱外的命令仍可能读取凭据。")
                }
                Coverage::Configured => {
                    tip.push_str("\n仅配置 OCE 目录拒读规则，实际效果取决于当前会话。")
                }
            }
        }
        if t.agent == install::Agent::AgyCli {
            tip.push_str("\n与 Antigravity 桌面版共用 MCP 配置。");
        }
        if let Some(error) = &self.error {
            tip.push_str(&format!("\n{error}"))
        } else if let Err(e) = &t.registration {
            tip.push_str(&format!("\n{e}"))
        } else if let Err(e) = &self.protected {
            tip.push_str(&format!("\n{e}"));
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
fn draw_check(p: &Painter, mid: Pos2, selected: bool, changeable: bool, muted: Color32) {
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

fn protection_card(ui: &mut Ui, enabled: &mut bool, migration: bool) -> bool {
    let (rect, mut response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 68.), Sense::click());
    if response.clicked() {
        *enabled = !*enabled;
        response.mark_changed();
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *enabled, "保护凭据目录"));
    let muted = brand::muted(ui);
    let color = if *enabled { brand::accent(ui) } else { muted };
    let p = ui.painter();
    p.rect_filled(
        rect,
        11.,
        color.gamma_multiply(if response.hovered() { 0.105 } else { 0.065 }),
    );
    let center = rect.left_center() + vec2(26., 0.);
    let stroke = Stroke::new(1.6_f32, color);
    let outline = [
        (0., -11.),
        (9., -7.),
        (9., 0.),
        (7., 5.),
        (4., 8.),
        (0., 11.),
        (-4., 8.),
        (-7., 5.),
        (-9., 0.),
        (-9., -7.),
    ];
    p.add(Shape::closed_line(
        outline.map(|(x, y)| center + vec2(x, y)).to_vec(),
        stroke,
    ));
    p.circle_filled(center - vec2(0., 2.), 2., color);
    p.line_segment([center, center + vec2(0., 3.)], stroke);
    let label = rect.left_center() + vec2(49., 0.);
    p.text(
        label - vec2(0., 11.),
        Align2::LEFT_CENTER,
        "保护凭据目录",
        FontId::proportional(14.),
        ui.visuals().text_color(),
    );
    let hint = if *enabled && migration {
        "撤回旧版 OCE 的全局设置，按原权限模式限制目录读取。"
    } else if *enabled {
        "限制客户端读取 OCE 目录，应用后请重启客户端。"
    } else {
        "本次不添加保护规则，已有规则保留。"
    };
    p.text(
        label + vec2(0., 11.),
        Align2::LEFT_CENTER,
        hint,
        FontId::proportional(12.),
        muted,
    );
    draw_check(
        p,
        rect.right_center() - vec2(21., 0.),
        *enabled,
        true,
        muted,
    );
    response.on_hover_cursor(CursorIcon::PointingHand).changed()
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
                    "目录保护",
                    "「部分保护」表示终端仍可能读取凭据。「未覆盖」表示当前模式无法单独限制目录。「已配置」仅表示规则已写入。",
                ),
                (
                    "Codex",
                    "标准 workspace-write 将切换为继承工作区权限的用户级模板，禁止访问 OCE 目录。",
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
    protect: bool,
}
impl Integration {
    pub(super) fn new() -> Self {
        match install::scan() {
            Ok(targets) => {
                let mut rows: Vec<_> = targets
                    .into_iter()
                    .map(|target| {
                        let mut row = Row {
                            protected: install::Guard::new(target.agent)
                                .and_then(|g| g.status())
                                .map_err(|e| e.to_string()),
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
                    protect: true,
                    message: String::new(),
                }
            }
            Err(e) => Self {
                rows: Vec::new(),
                sync: true,
                protect: true,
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
            if row.pending(self.protect) {
                row.error = row.apply(self.protect).err().map(|e| e.to_string());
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
        for (offset, text) in [(12., "客户端"), (157., "检测"), (274., "目录保护")] {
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
                row.draw(ui, self.protect);
                if row.selected != was {
                    self.message.clear()
                }
            }
        });
        ui.add_space(10.);
        if protection_card(ui, &mut self.protect, self.rows.iter().any(Row::migrate)) {
            self.message.clear();
            for row in &mut self.rows {
                row.error = None;
            }
        }
        ui.add_space(14.);
        let count = self.rows.iter().filter(|r| r.pending(self.protect)).count();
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
