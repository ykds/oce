use super::*;
mod bindings;
use bindings::ACTIONS;
pub(crate) use bindings::{Bindings, Command, map_cancel};

const CAP: f32 = 24.;
const STEP: f32 = CAP + 4.;
const CTRL: u8 = 1;
const OPT: u8 = 2;
const SHIFT: u8 = 4;
const CMD: u8 = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Shortcut {
    key: char,
    modifiers: u8,
}

impl Default for Shortcut {
    fn default() -> Self {
        Self {
            key: 'J',
            modifiers: if cfg!(target_os = "windows") {
                CTRL | OPT
            } else {
                CTRL | OPT | CMD
            },
        }
    }
}

impl Shortcut {
    pub fn valid(self) -> bool {
        (self.key.is_ascii_uppercase() || self.key.is_ascii_digit())
            && self.modifiers < 16
            && self.modifiers.count_ones() >= 2
    }

    fn capture(key: Key, m: Modifiers) -> Option<Self> {
        Self::from_key(key, m).filter(|value| value.valid())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn captures_physical_chords_only() {
        let m = Modifiers {
            ctrl: true,
            alt: true,
            mac_cmd: cfg!(target_os = "macos"),
            ..Default::default()
        };
        assert_eq!(Shortcut::capture(Key::J, m), Some(Shortcut::default()));
        assert!(Shortcut::capture(Key::Num7, m).is_some());
        assert!(Shortcut::capture(Key::J, Modifiers::CTRL).is_none());
        assert!(Shortcut::capture(Key::Enter, m).is_none());
        assert!(
            !Shortcut {
                key: 'A',
                modifiers: 17
            }
            .valid()
        );
    }
}

unsafe extern "C" {
    fn oce_prepare_key(key: u8, modifiers: u8) -> i32;
    fn oce_finish_key(commit: bool);
}

#[derive(Default)]
pub struct Recorder {
    current: Bindings,
    registered: bool,
    pub open: bool,
    recording: Option<Command>,
    error: Option<String>,
}

impl Recorder {
    pub fn new(c: &Context) -> Self {
        let mut recorder = Self::default();
        match config::load_shortcut() {
            Ok(current) => recorder.current = current,
            Err(e) => recorder.error = Some(format!("无法读取快捷键设置。{e}")),
        }
        recorder.current.publish(c);
        let s = recorder.current.global;
        if unsafe { oce_prepare_key(s.key as u8, s.modifiers) } == 0 {
            unsafe { oce_finish_key(true) };
            recorder.registered = true;
        }
        recorder
    }

    fn apply(&mut self, c: &Context, next: Bindings, global: bool) {
        let change_global = global && (!self.registered || next.global != self.current.global);
        if change_global {
            let s = next.global;
            let result = unsafe { oce_prepare_key(s.key as u8, s.modifiers) };
            if result != 0 {
                self.error = Some(
                    if result == -9878 {
                        "组合已被占用，请换一组"
                    } else {
                        "无法注册，请换一组"
                    }
                    .into(),
                );
                return;
            }
        }
        let saved = config::save_shortcut(&next);
        if change_global {
            unsafe { oce_finish_key(saved.is_ok()) }
        }
        if let Err(e) = saved {
            self.error = Some(format!("快捷键未保存。{e}"));
            return;
        }
        self.registered |= change_global;
        next.publish(c);
        self.current = next;
        self.cancel();
    }

    fn set(&mut self, c: &Context, action: Command, value: Shortcut) {
        match self.current.changed(action, value) {
            Ok(next) => self.apply(c, next, action == Command::Global),
            Err(e) => self.error = Some(e),
        }
    }

    pub fn cancel(&mut self) {
        self.recording = None;
        self.error = None;
    }

    pub fn global_pressed(&mut self) {
        if self.recording == Some(Command::Global) {
            self.cancel();
        } else {
            self.error = Some("该组合已用于唤起快捷查询".into());
        }
    }

    pub fn registered(&self) -> bool {
        self.registered
    }
    pub fn recording(&self) -> bool {
        self.recording.is_some()
    }

    pub fn listen(&mut self, c: &Context) {
        let Some(action) = self.recording else { return };
        if c.input(|i| i.events.contains(&Event::WindowFocused(false))) {
            self.cancel();
            return;
        }
        let mut pressed = None;
        c.input_mut(|i| {
            i.events.retain(|event| match event {
                Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                } => {
                    pressed.get_or_insert((physical_key.unwrap_or(*key), *modifiers));
                    false
                }
                Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Copy | Event::Key { .. } => {
                    false
                }
                _ => true,
            });
        });
        if let Some((key, modifiers)) = pressed {
            if key == Key::Escape {
                self.cancel();
            } else if action == Command::Global {
                if let Some(value) = Shortcut::capture(key, modifiers) {
                    self.set(c, action, value);
                } else {
                    self.error = Some("请按至少两个修饰键和一个字母或数字".into());
                }
            } else if let Some(value) = Shortcut::from_key(key, modifiers) {
                self.set(c, action, value);
            } else {
                self.error = Some("请使用字母、数字或回车键".into());
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.row(ui, Command::Global);
        if !self.open && (self.recording() || self.error.is_some()) {
            let hint = self
                .error
                .as_deref()
                .unwrap_or("至少两个修饰键 + 字母或数字，Esc 取消");
            let layer = ui
                .ctx()
                .layer_painter(LayerId::new(Order::Tooltip, ui.id().with("shortcut-hint")));
            let color = if self.error.is_some() {
                ui.visuals().error_fg_color
            } else {
                ui.visuals().text_color()
            };
            let text = layer.layout_no_wrap(hint.into(), FontId::proportional(13.), color);
            let origin = ui.min_rect().right_bottom() + vec2(32., -21. - text.size().y / 2.);
            let bubble = Rect::from_min_size(origin, text.size()).expand2(vec2(12., 8.));
            layer.add(ui.visuals().popup_shadow.as_shape(bubble, 9.));
            layer.rect_filled(bubble, 9., ui.visuals().window_fill());
            layer.galley(origin, text, color);
        }
    }

    fn row(&mut self, ui: &mut Ui, action: Command) {
        let chord = self.current.get(action);
        let active = self.recording == Some(action);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::hover());
        let width = if active { 108. } else { chord.width() };
        let right = if self.open { 42. } else { 9. };
        let center = row.right_center() - vec2(right + width / 2., 0.);
        let rect = Rect::from_center_size(center, vec2(width, 28.));
        let button = ui
            .interact(rect, ui.id().with(("record", action)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let title = if self.open {
            action.title()
        } else {
            "快捷查询"
        };
        button.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, true, format!("修改{title}快捷键"))
        });
        if active && button.clicked_elsewhere() {
            self.cancel();
        }
        if button.clicked() {
            self.cancel();
            if !active {
                self.recording = Some(action);
            }
        }
        let p = ui.painter();
        let ink = if active || button.hovered() || button.has_focus() {
            brand::accent(ui)
        } else {
            ui.visuals().text_color()
        };
        p.text(
            row.left_center() + vec2(9., 0.),
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(14.),
            ui.visuals().text_color(),
        );
        if active {
            p.rect_filled(rect, 7., ink.gamma_multiply(0.08));
            p.rect_stroke(rect, 7., Stroke::new(1_f32, ink), StrokeKind::Inside);
            p.text(
                center,
                Align2::CENTER_CENTER,
                "按下组合键",
                FontId::proportional(13.),
                ink,
            );
        } else {
            chord.draw(ui, center, ink);
            button.on_hover_text("点击修改快捷键");
        }
        if chord != action.initial() || action == Command::Global && !self.registered {
            let m = if self.open {
                row.right_center() - vec2(15., 0.)
            } else {
                rect.left_center() - vec2(17., 0.)
            };
            let reset = ui
                .interact(
                    Rect::from_center_size(m, Vec2::splat(26.)),
                    ui.id().with(("restore", action)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(format!("恢复默认快捷键  {}", action.initial().label()));
            reset.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "恢复默认快捷键"));
            let line = Stroke::new(
                1.4_f32,
                if reset.hovered() || reset.has_focus() {
                    brand::accent(ui)
                } else {
                    brand::muted(ui)
                },
            );
            p.line(
                (0..=24)
                    .map(|i| m + Vec2::angled(-1.57 + i as f32 * 0.19) * 5.5)
                    .collect(),
                line,
            );
            p.line(
                vec![m + vec2(1., -9.), m + vec2(-2., -5.5), m + vec2(1., -2.)],
                line,
            );
            if reset.clicked() {
                self.set(ui.ctx(), action, action.initial());
            }
        }
    }

    pub fn dialog(&mut self, c: &Context) {
        if !self.open {
            return;
        }
        let mut close = false;
        let response = Modal::new(Id::new("shortcut-settings"))
            .frame(
                Frame::window(&c.style())
                    .inner_margin(18)
                    .corner_radius(14.),
            )
            .show(c, |ui| {
                ui.set_width(468.);
                ui.spacing_mut().item_spacing.y = 3.;
                ui.horizontal(|ui| {
                    ui.heading("快捷键");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = ui.button("完成").clicked();
                    });
                });
                ui.add_space(5.);
                if let Some(error) = &self.error {
                    ui.add(
                        Label::new(RichText::new(error).color(ui.visuals().error_fg_color))
                            .truncate(),
                    )
                    .on_hover_text(error);
                } else if !self.registered && !self.recording() {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "全局快捷键未注册，请更换组合或重试。",
                    );
                } else {
                    ui.label(
                        RichText::new(match self.recording {
                            Some(Command::Global) => "至少两个修饰键 + 字母或数字，Esc 取消录制",
                            Some(_) if cfg!(target_os = "windows") => {
                                "按 Ctrl 搭配字母、数字或回车，Esc 取消录制"
                            }
                            Some(_) => "按 ⌘ 或 ⌃ 搭配字母、数字或回车，Esc 取消录制",
                            None => "点击右侧键帽修改，修改后自动保存。",
                        })
                        .color(brand::muted(ui)),
                    );
                }
                ui.add_space(6.);
                for action in ACTIONS {
                    if let Some(title) = match action {
                        Command::Global => Some("快捷查询"),
                        Command::Run => Some("工作台与编辑器"),
                        _ => None,
                    } {
                        ui.separator();
                        ui.label(RichText::new(title).size(12.).color(brand::accent(ui)));
                    }
                    self.row(ui, action);
                }
                ui.separator();
                if ui.button("全部恢复默认").clicked() {
                    self.apply(c, Bindings::default(), true);
                }
            });
        if close || response.should_close() {
            self.cancel();
            self.open = false;
        }
    }
}

impl Shortcut {
    fn width(self) -> f32 {
        self.last_width() + STEP * self.modifiers.count_ones() as f32
    }
    fn last_width(self) -> f32 {
        if self.key.is_control() { 50. } else { CAP }
    }
    fn draw(self, ui: &Ui, center: Pos2, ink: Color32) {
        let p = ui.painter();
        let fill = if ui.visuals().dark_mode {
            Color32::from_rgb(72, 79, 94)
        } else {
            Color32::from_rgb(253, 253, 254)
        };
        let keycap = |m, width| {
            let cap = Rect::from_center_size(m, vec2(width, CAP));
            p.add(brand::shadow(ui.visuals().dark_mode, 1, 4, 13).as_shape(cap, 6.));
            p.rect_filled(cap, 6., fill);
            p.rect_stroke(
                cap,
                6.,
                Stroke::new(1_f32, ink.gamma_multiply(0.075)),
                StrokeKind::Inside,
            );
        };
        let stroke = Stroke::new(1.55_f32, ink);
        let mut m = center - vec2((self.width() - CAP) / 2., 0.);
        for flag in [CTRL, OPT, SHIFT, CMD] {
            if self.modifiers & flag == 0 {
                continue;
            }
            keycap(m, CAP);
            if cfg!(target_os = "windows") {
                let label = match flag {
                    CTRL => "Ctrl",
                    OPT => "Alt",
                    SHIFT => "Shift",
                    _ => "Win",
                };
                p.text(
                    m,
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(10.),
                    ink,
                );
                m.x += STEP;
                continue;
            }
            let line = |points: &[(f32, f32)]| {
                p.line(
                    points.iter().map(|&(x, y)| m + vec2(x, y)).collect(),
                    stroke,
                )
            };
            match flag {
                CTRL => {
                    line(&[(-5., 1.), (0., -4.), (5., 1.)]);
                }
                OPT => {
                    line(&[(-6., -5.), (-3., -5.), (3., 5.), (6., 5.)]);
                    line(&[(1., -5.), (6., -5.)]);
                }
                SHIFT => {
                    line(&[
                        (-3., 6.),
                        (-3., 0.),
                        (-6., 0.),
                        (0., -6.),
                        (6., 0.),
                        (3., 0.),
                        (3., 6.),
                        (-3., 6.),
                    ]);
                }
                CMD => {
                    p.rect_stroke(
                        Rect::from_center_size(m, Vec2::splat(5.)),
                        0.,
                        stroke,
                        StrokeKind::Middle,
                    );
                    for x in [-1., 1.] {
                        for y in [-1., 1.] {
                            p.circle_stroke(m + vec2(4.4 * x, 4.4 * y), 1.9, stroke);
                        }
                    }
                }
                _ => unreachable!(),
            }
            m.x += STEP;
        }
        m.x += (self.last_width() - CAP) / 2.;
        keycap(m, self.last_width());
        p.text(
            m,
            Align2::CENTER_CENTER,
            Self {
                modifiers: 0,
                ..self
            }
            .label(),
            FontId::proportional(15.),
            ink,
        );
    }
}

#[test]
fn history_does_not_trigger_for_another_chord_or_auto_repeat() {
    let c = Context::default();
    let mut app = App::new(&c);
    for (modifiers, repeat) in [
        (Modifiers::COMMAND | Modifiers::ALT, false),
        (Modifiers::COMMAND, true),
    ] {
        let input = RawInput {
            events: vec![Event::Key {
                key: Key::Y,
                physical_key: Some(Key::Y),
                pressed: true,
                repeat,
                modifiers,
            }],
            ..Default::default()
        };
        let _ = c.run(input, |ctx| {
            app.history_keys(ctx);
        });
        assert!(app.activity.open.is_none());
    }
}
