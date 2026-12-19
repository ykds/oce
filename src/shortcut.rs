use super::*;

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
        let name = key.name();
        let candidate = Self {
            key: name.chars().next()?,
            modifiers: ((m.ctrl as u8) * CTRL)
                | ((m.alt as u8) * OPT)
                | ((m.shift as u8) * SHIFT)
                | ((m.mac_cmd as u8) * CMD),
        };
        (name.len() == 1 && candidate.valid()).then_some(candidate)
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
    current: Shortcut,
    registered: bool,
    recording: bool,
    error: Option<&'static str>,
}

impl Recorder {
    pub fn new() -> Self {
        let mut recorder = Self::default();
        let value = config::load_shortcut().unwrap_or_default();
        recorder.current = value;
        recorder.set(value, false);
        recorder
    }

    fn set(&mut self, value: Shortcut, save: bool) {
        if self.registered && self.current == value {
            self.cancel();
            return;
        }
        let result = unsafe { oce_prepare_key(value.key as u8, value.modifiers) };
        if result != 0 {
            self.error = Some(if result == -9878 {
                // Carbon eventHotKeyExistsErr
                "组合已被占用，请换一组"
            } else {
                "无法注册，请换一组"
            });
            return;
        }
        let ok = !save || config::save_shortcut(value).is_ok();
        unsafe { oce_finish_key(ok) }
        if ok {
            self.current = value;
            self.registered = true;
            self.cancel();
        } else {
            self.error = Some("未能保存，请检查目录权限");
        }
    }

    pub fn cancel(&mut self) {
        self.recording = false;
        if self.registered {
            self.error = None;
        }
    }

    pub fn registered(&self) -> bool {
        self.registered
    }

    pub fn recording(&self) -> bool {
        self.recording
    }

    fn listen(&mut self, ui: &Ui) {
        let mut pressed = None;
        ui.input_mut(|i| {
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
        match pressed {
            Some((Key::Escape, _)) => self.cancel(),
            Some((key, m)) => match Shortcut::capture(key, m) {
                Some(s) => self.set(s, true),
                None => self.error = Some("请按至少两个修饰键和一个字母或数字"),
            },
            None => {}
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if self.recording {
            self.listen(ui);
        }
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::hover());
        let width = CAP + STEP * self.current.modifiers.count_ones() as f32;
        let center = row.right_center() - vec2(9. + width / 2., 0.);
        let rect = Rect::from_center_size(center, vec2(width, 28.));
        let button = ui
            .interact(rect, ui.id().with("record"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "修改快捷查询快捷键"));
        if self.recording && button.clicked_elsewhere() {
            self.cancel();
        }
        if button.clicked() {
            if self.recording {
                self.cancel();
            } else {
                self.recording = true;
                self.error = None;
            }
        }
        let p = ui.painter();
        let ink = if self.recording || button.hovered() || button.has_focus() {
            brand::accent(ui)
        } else {
            ui.visuals().text_color()
        };
        p.text(
            row.left_center() + vec2(9., 0.),
            Align2::LEFT_CENTER,
            "快捷查询",
            FontId::proportional(14.),
            ui.visuals().text_color(),
        );
        let show_status = button.hovered() || button.has_focus();
        if self.recording {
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
            self.current.draw(ui, center, ink);
            if self.registered && self.error.is_none() {
                button.on_hover_text("点击修改快捷键");
            }
        }
        if self.current != Shortcut::default() || !self.registered {
            let m = rect.left_center() - vec2(17., 0.);
            let reset = ui
                .interact(
                    Rect::from_center_size(m, Vec2::splat(26.)),
                    ui.id().with("restore"),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("恢复默认快捷键");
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
                self.set(Shortcut::default(), true);
            }
        }
        if self.recording
            || (self.registered && self.error.is_some())
            || (!self.registered && show_status)
        {
            let hint = self.error.unwrap_or(if self.recording {
                "至少两个修饰键 + 字母或数字，Esc 取消"
            } else {
                "快捷键未启用，请重新设置"
            });
            // The settings popup is bottom-anchored. Keep feedback out of its measured height.
            let overlay = ui
                .ctx()
                .layer_painter(LayerId::new(Order::Tooltip, ui.id().with("shortcut-hint")));
            let color = if self.error.is_some() {
                ui.visuals().error_fg_color
            } else {
                ui.visuals().text_color()
            };
            let text = overlay.layout_no_wrap(hint.into(), FontId::proportional(13.), color);
            let origin = row.right_center() + vec2(20., -text.size().y / 2.);
            let bubble =
                Rect::from_min_size(origin + vec2(12., 0.), text.size()).expand2(vec2(12., 8.));
            overlay.add(ui.visuals().popup_shadow.as_shape(bubble, 9.));
            overlay.rect(
                bubble,
                9.,
                ui.visuals().window_fill(),
                Stroke::new(1_f32, brand::muted(ui).gamma_multiply(0.11)),
                StrokeKind::Inside,
            );
            overlay.galley(origin + vec2(12., 0.), text, color);
        }
    }
}

impl Shortcut {
    fn draw(self, ui: &Ui, center: Pos2, ink: Color32) {
        let p = ui.painter();
        let fill = if ui.visuals().dark_mode {
            Color32::from_rgb(72, 79, 94)
        } else {
            Color32::from_rgb(253, 253, 254)
        };
        let keycap = |m| {
            let cap = Rect::from_center_size(m, Vec2::splat(CAP));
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
        let mut m = center - vec2(STEP / 2. * self.modifiers.count_ones() as f32, 0.);
        for flag in [CTRL, OPT, SHIFT, CMD] {
            if self.modifiers & flag == 0 {
                continue;
            }
            keycap(m);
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
        keycap(m);
        p.text(
            m,
            Align2::CENTER_CENTER,
            self.key,
            FontId::proportional(15.),
            ink,
        );
    }
}
