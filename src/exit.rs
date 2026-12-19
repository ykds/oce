use super::*;

#[test]
fn repeated_window_close_requires_explicit_confirmation() {
    let ctx = Context::default();
    let mut state = Exit::default();
    for approved in [false, false, true] {
        if approved {
            state = Exit::Approved;
        }
        let mut input = RawInput::default();
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .events
            .push(ViewportEvent::Close);
        let out = ctx.run(input, |c| state.handle_request(c));
        assert_eq!(
            out.viewport_output[&ViewportId::ROOT]
                .commands
                .contains(&ViewportCommand::CancelClose),
            !approved
        );
        assert_eq!(state == Exit::Confirm, !approved);
    }
}

#[derive(Default, PartialEq)]
pub(super) enum Exit {
    #[default]
    Idle,
    Confirm,
    Approved,
}
impl Exit {
    pub(super) fn handle_request(&mut self, c: &Context) {
        if *self != Self::Approved && c.input(|i| i.viewport().close_requested()) {
            c.send_viewport_cmd(ViewportCommand::CancelClose);
            *self = Self::Confirm;
        }
    }

    pub(super) fn approve(&mut self, c: &Context) {
        *self = Self::Approved;
        c.send_viewport_cmd(ViewportCommand::Close);
    }
}
impl App {
    pub(super) fn exit_dialog(&mut self, c: &Context) {
        let modal = Modal::new(Id::new("exit-oce"))
            .frame(
                Frame::window(&c.style())
                    .inner_margin(22)
                    .corner_radius(16.),
            )
            .show(c, |ui| {
                ui.set_width(362.);
                ui.horizontal(|ui| {
                    ui.image((self.brand.mark.id(), Vec2::splat(42.)));
                    ui.add_space(4.);
                    ui.vertical(|ui| {
                        ui.heading("关闭 OCE 窗口？");
                        ui.colored_label(brand::muted(ui), "后台运行可保留连接和查询。");
                    });
                });
                ui.add_space(6.);
                if !self.tabs.is_empty() {
                    ui.label(format!(
                        "退出会关闭 {} 个标签页，未保存的查询会丢失。",
                        self.tabs.len()
                    ));
                }
                if self.quick.has_draft() && self.tabs.is_empty() {
                    ui.label("退出会丢失快捷窗口中的临时查询。");
                }
                if self.draft.is_some() {
                    ui.label("未保存的连接设置会丢失。");
                } else if self.tabs.is_empty()
                    && !self.quick.has_draft()
                    && !self.sessions.open.is_empty()
                {
                    ui.label("退出后将断开所有数据库连接。");
                }
                if self.tabs.iter().any(|t| t.job.is_some()) || self.quick.busy() {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "正在执行的查询可能仍会在服务器上运行。",
                    );
                }
                ui.add_space(8.);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let quit = ui.add_sized([92., 32.], Button::new("退出 OCE"));
                    #[cfg(target_os = "windows")]
                    let can_hide = self.menu.as_ref().is_some_and(menu::Menu::can_hide);
                    #[cfg(target_os = "macos")]
                    let can_hide = true;
                    let background = ui
                        .add_enabled(can_hide, Button::new("后台运行").min_size(vec2(96., 32.)))
                        .on_disabled_hover_text("请先启用托盘图标或可用的全局快捷键")
                        .on_hover_text("保留连接，使用已设置的快捷键打开快捷查询");
                    let cancel = ui.add_sized(
                        [80., 32.],
                        Button::new(RichText::new("取消").color(Color32::WHITE))
                            .fill(BLUE)
                            .stroke(Stroke::NONE),
                    );
                    if !ui.memory(|m| {
                        m.has_focus(quit.id) || m.has_focus(cancel.id) || m.has_focus(background.id)
                    }) {
                        cancel.request_focus();
                    }
                    (cancel.clicked(), quit.clicked(), background.clicked())
                })
                .inner
            });
        if modal.inner.0 || modal.should_close() {
            self.exit = Exit::Idle;
        } else if modal.inner.2 {
            self.exit = Exit::Idle;
            if let Some(menu) = &mut self.menu {
                menu.hide();
            }
        } else if modal.inner.1 {
            self.exit.approve(c);
        }
    }
}
