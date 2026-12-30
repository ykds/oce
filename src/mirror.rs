// Compiled only into the local Playwright harness. No listening socket.
use eframe::egui::*;
unsafe extern "C" {
    fn oce_test(action: i32) -> i32;
}
use std::{fs, time::Duration};
#[derive(Default)]
pub struct Bridge {
    frames: usize,
    settle: Option<std::time::Instant>,
    initialized: bool,
    check: Option<i32>,
    pub embed_quick: bool,
    repeat: Option<String>,
}
impl Bridge {
    pub fn feed(&mut self, c: &Context, input: &mut RawInput, exit: &mut super::exit::Exit) {
        c.request_repaint_after(Duration::from_millis(40));
        for event in &input.events {
            if let Event::Screenshot { image, .. } = event {
                if let Some(check) = self.check.take() {
                    assert_eq!(
                        unsafe { oce_test(check.abs()) },
                        i32::from(check > 0),
                        "native menu check {check}"
                    );
                }
                // Playwright sees the content view only. Check the native window separately.
                #[cfg(target_os = "macos")]
                if std::env::var_os("CHECK_TITLEBAR").is_some() {
                    use objc2_app_kit::NSAppearanceCustomization;
                    assert_eq!(unsafe { oce_test(17) }, 1, "opaque main title bar");
                    let window = super::brand::native_window().unwrap();
                    assert_eq!(window.titlebarAccessoryViewControllers().len(), 0);
                    let name = window.effectiveAppearance().name().to_string();
                    eprintln!("OCE native appearance: {name}");
                    assert_eq!(name.contains("Dark"), c.style().visuals.dark_mode);
                }
                let bytes: Vec<_> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                image::save_buffer(
                    ".tools/new.png",
                    &bytes,
                    image.width() as _,
                    image.height() as _,
                    image::ColorType::Rgba8,
                )
                .unwrap();
                fs::rename(".tools/new.png", ".tools/frame.png").unwrap();
            }
        }
        if let Some(cmd) = self.repeat.take().or_else(|| {
            let cmd = fs::read_to_string(".tools/action").ok()?;
            fs::remove_file(".tools/action").unwrap();
            Some(cmd)
        }) {
            // A restored macOS window can have a different size from Playwright's viewport.
            if !self.initialized {
                self.initialized = true;
                c.send_viewport_cmd(ViewportCommand::InnerSize(vec2(1220., 790.)));
            }
            let cmd = if let Some(coords) = cmd.strip_prefix("double:") {
                self.repeat = Some(coords.to_string());
                coords.to_string()
            } else {
                cmd
            };
            if matches!(cmd.as_str(), "outside" | "outside-editor" | "native-esc") {
                assert_eq!(
                    unsafe { oce_test(if cmd == "native-esc" { 13 } else { 10 }) },
                    1
                );
                self.check = Some(if cmd == "outside-editor" { 14 } else { -11 });
            }
            if cmd == "native-text" {
                self.check = Some(12);
            } else if cmd == "native-enter"
                && std::env::var_os("DRAWER_CHECK").is_some()
                && unsafe { oce_test(12) } == 1
            {
                self.check = Some(16);
            }
            if cmd == "native-enter" || cmd == "native-text" {
                assert_eq!(
                    unsafe { oce_test(if cmd == "native-enter" { 8 } else { 9 }) },
                    1
                );
            }
            if cmd == "icon-off" || cmd == "icon-on" {
                self.check = Some(if cmd == "icon-on" { 7 } else { -7 });
            }
            if cmd == "hidden" {
                self.check = Some(-6);
            }
            let action = match cmd.as_str() {
                "menu-quick" | "quick-preview" => 1,
                "menu-main" => 2,
                "menu-exit" => 3,
                "hotkey" => 4,
                _ => 0,
            };
            if action > 0 {
                self.embed_quick = cmd == "quick-preview";
                assert_eq!(unsafe { oce_test(action) }, 1);
                if self.embed_quick {
                    c.send_viewport_cmd(ViewportCommand::InnerSize(super::quick::EDITOR));
                } else {
                    self.check = Some(if action == 1 || action == 4 { 5 } else { 6 });
                }
            }
            if let Some(letter) = cmd.strip_prefix("chord-") {
                if letter == "8" {
                    assert_eq!(unsafe { oce_test(15) }, 1);
                }
                let key = Key::from_name(letter).unwrap();
                let modifiers = Modifiers {
                    ctrl: true,
                    shift: letter == "9",
                    alt: true,
                    mac_cmd: cfg!(target_os = "macos"),
                    command: true,
                    ..Default::default()
                };
                for pressed in [true, false] {
                    input.events.push(Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed,
                        repeat: false,
                        modifiers,
                    });
                }
            }
            if cmd == "sql-next" {
                for pressed in [true, false] {
                    input.events.push(Event::Key {
                        key: Key::A,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::COMMAND,
                    });
                }
                input
                    .events
                    .push(Event::Text("SELECT 84 AS answer;".into()));
            }
            if cmd == "mongo-table" || cmd == "mongo-filter" {
                input.events.push(Event::Text(
                    if cmd == "mongo-table" {
                        "devices"
                    } else {
                        "{}"
                    }
                    .into(),
                ));
            }
            if cmd == "paste-nodes" {
                input
                    .events
                    .push(Event::Paste(std::env::var("OCE_TEST_NODES").unwrap()));
            }
            if cmd == "sql-input" {
                input
                    .events
                    .push(Event::Text("SELECT 42 AS answer;".to_string()));
            }
            if cmd == "narrow" {
                c.send_viewport_cmd(ViewportCommand::InnerSize(vec2(900., 650.)));
            }
            if cmd == "quit" {
                exit.approve(c);
            }
            #[cfg(target_os = "windows")]
            if cmd == "close-window" {
                assert_eq!(unsafe { oce_test(18) }, 1);
            }
            #[cfg(target_os = "macos")]
            if cmd == "close-window" {
                let window = super::brand::native_window().unwrap();
                window.performClose(None);
            }
            if cmd == "fixture" || cmd == "invalid" {
                input.events.push(Event::Text(if cmd == "fixture" {
                    std::env::var("OCE_TEST_INPUT").unwrap()
                } else {
                    "invalid".to_owned()
                }));
            } else if matches!(
                cmd.as_str(),
                "save-query" | "save-as" | "find-query" | "history"
            ) {
                let modifiers = Modifiers {
                    command: true,
                    ctrl: cfg!(target_os = "windows"),
                    mac_cmd: cfg!(target_os = "macos"),
                    shift: cmd == "save-as",
                    ..Default::default()
                };
                for pressed in [true, false] {
                    input.events.push(Event::Key {
                        key: match cmd.as_str() {
                            "history" => Key::Y,
                            "find-query" => Key::P,
                            _ => Key::S,
                        },
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    });
                }
            } else if matches!(cmd.as_str(), "enter" | "escape" | "tab") {
                for pressed in [true, false] {
                    input.events.push(Event::Key {
                        key: match cmd.as_str() {
                            "escape" => Key::Escape,
                            "tab" => Key::Tab,
                            _ => Key::Enter,
                        },
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Default::default(),
                    })
                }
            } else if let Some(delta) = cmd.strip_prefix("wheel:") {
                let (dx, dy) = delta.split_once(',').unwrap();
                input.events.push(Event::PointerMoved(pos2(480., 560.)));
                input.events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(-dx.parse::<f32>().unwrap(), -dy.parse::<f32>().unwrap()),
                    modifiers: Default::default(),
                });
            } else if let Some((x, y)) = cmd.split_once(',') {
                let (action, x) = x.split_once(':').unwrap_or(("click", x));
                let pos = pos2(x.parse().unwrap(), y.parse().unwrap());
                input.events.push(Event::PointerMoved(pos));
                let buttons: &[bool] = match action {
                    "move" => &[],
                    "down" => &[true],
                    "up" => &[false],
                    _ => &[true, false],
                };
                for &pressed in buttons {
                    input.events.push(Event::PointerButton {
                        pos,
                        button: if action == "right" {
                            PointerButton::Secondary
                        } else {
                            PointerButton::Primary
                        },
                        pressed,
                        modifiers: Default::default(),
                    })
                }
            }
            if cmd == "native-enter" {
                // Frame counts vary with ProMotion and background rendering.
                self.settle = Some(std::time::Instant::now() + Duration::from_millis(900));
            }
            self.frames = if cmd == "quick-preview" {
                20
            } else if self.check == Some(16)
                || (self.embed_quick
                    && (cmd == "enter" || cmd.contains(',') && !cmd.starts_with("move:")))
            {
                42
            } else {
                14
            };
        }
        if self.frames > 0 {
            self.frames -= 1;
            if self.frames == 0
                && self
                    .settle
                    .is_some_and(|until| std::time::Instant::now() < until)
            {
                self.frames = 1;
            }
            if self.frames == 0 {
                self.settle = None;
                c.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()))
            }
        }
    }
}
