use super::*;

#[cfg(all(target_os = "windows", not(any(test, feature = "mirror"))))]
fn trash_app() -> anyhow::Result<()> {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe()?;
    anyhow::ensure!(
        exe.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("oce.exe")),
        "请从 oce.exe 启动卸载"
    );
    let system =
        std::env::var_os("SystemRoot").ok_or_else(|| anyhow::anyhow!("找不到 Windows 系统目录"))?;
    // The executable stays locked until we exit. Keep its path out of the script text.
    std::process::Command::new(
        std::path::PathBuf::from(system).join("System32/WindowsPowerShell/v1.0/powershell.exe"),
    )
    .creation_flags(0x08000000)
    .env("OCE_REMOVE_PATH", exe)
    .env("OCE_REMOVE_PID", std::process::id().to_string())
    .args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        include_str!("windows/recycle.ps1"),
    ])
    .spawn()?;
    Ok(())
}
#[cfg(all(target_os = "macos", not(any(test, feature = "mirror"))))]
fn trash_app() -> anyhow::Result<()> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let exe = std::env::current_exe()?;
    let app = exe
        .ancestors()
        .nth(3)
        .ok_or_else(|| anyhow::anyhow!("未找到应用包"))?;
    anyhow::ensure!(
        app.extension().is_some_and(|v| v == "app")
            && app.join("Contents/MacOS/oce") == exe
            && app.join("Contents/Info.plist").is_file(),
        "请从 OCE.app 启动卸载"
    );
    let url = NSURL::fileURLWithPath(&NSString::from_str(
        app.to_str()
            .ok_or_else(|| anyhow::anyhow!("应用路径无效"))?,
    ));
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|e| anyhow::anyhow!("{}", e.localizedDescription()))
}
#[cfg(any(test, feature = "mirror"))]
fn trash_app() -> anyhow::Result<()> {
    Ok(())
}

#[derive(Default)]
pub struct Confirmation {
    error: String,
    focused: bool,
    registration_failed: bool,
    keep_registration: bool,
}

impl App {
    pub fn uninstall_dialog(&mut self, c: &Context) {
        let Some(dialog) = self.uninstall.as_mut() else {
            return;
        };
        let modal = Modal::new(Id::new("uninstall-oce"))
            .frame(
                Frame::window(&c.style())
                    .inner_margin(24)
                    .corner_radius(16.),
            )
            .show(c, |ui| {
                ui.set_width(410.);
                let warning = if ui.visuals().dark_mode {
                    ui.visuals().error_fg_color
                } else {
                    Color32::from_rgb(177, 38, 47)
                };
                let tint = if ui.visuals().dark_mode {
                    Color32::from_rgb(55, 49, 43)
                } else {
                    Color32::from_rgb(255, 235, 235)
                };
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(46.), Sense::hover());
                    let m = r.center();
                    let paint = ui.painter();
                    paint.rect_filled(r, 13., tint);
                    paint.add(Shape::closed_line(
                        vec![m + vec2(0., -13.), m + vec2(14., 11.), m + vec2(-14., 11.)],
                        Stroke::new(2.2_f32, warning),
                    ));
                    paint.line_segment(
                        [m - vec2(0., 4.), m + vec2(0., 3.)],
                        Stroke::new(2.5_f32, warning),
                    );
                    paint.circle_filled(m + vec2(0., 7.), 1.4, warning);
                    ui.add_space(3.);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.;
                        ui.label(
                            RichText::new("卸载 OCE 并清除本机配置？")
                                .strong()
                                .size(20.),
                        );
                        ui.label(
                            RichText::new(if cfg!(target_os="windows") {"退出后尝试将当前 oce.exe 移入回收站。其他副本共享的配置也会被清除，数据库数据保留。"} else {"应用将移到废纸篓，数据库中的数据会保留。"})
                                .color(brand::muted(ui))
                                .size(13.),
                        );
                    });
                });
                ui.add_space(4.);
                Frame::new()
                    .fill(tint)
                    .corner_radius(10.)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.set_width(382.);
                        ui.label(
                            RichText::new("以下内容将永久删除，无法恢复")
                                .size(15.)
                                .strong()
                                .color(warning),
                        );
                        let configs = if self.locked || self.list.is_empty() {
                            "全部连接配置".to_owned()
                        } else {
                            format!("{} 份连接配置", self.list.len())
                        };
                        ui.label(format!(
                            "{configs}、收藏查询、查询历史、保存的密码、主密钥（含系统凭据）、外观和图标设置。"
                        ));
                        if !dialog.keep_registration {
                            ui.label("同时移除此副本的 MCP 注册及旧版 OCE 添加的目录保护规则。");
                        }
                        if !self.tabs.is_empty() {
                            ui.label(
                                RichText::new(format!(
                                    "将关闭 {} 个标签页，未保存的查询会丢失。",
                                    self.tabs.len()
                                ))
                                .strong(),
                            );
                        }
                    });
                if self.tabs.iter().any(|t| t.job.is_some()) {
                    ui.label("正在执行的查询可能仍会在服务器上运行。");
                }
                if !dialog.error.is_empty() {
                    ui.colored_label(warning, &dialog.error);
                    if dialog.registration_failed {
                        ui.checkbox(
                            &mut dialog.keep_registration,
                            "跳过未处理的客户端配置，继续卸载 OCE",
                        );
                    }
                }
                ui.add_space(6.);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let remove = ui.add(
                        Button::new(
                            RichText::new("清除配置并卸载")
                                .color(Color32::WHITE)
                                .strong(),
                        )
                        .fill(if ui.visuals().dark_mode {
                            Color32::from_rgb(116, 89, 59)
                        } else {
                            Color32::from_rgb(192, 40, 51)
                        })
                        .corner_radius(8.)
                        .min_size(vec2(130., 36.)),
                    );
                    let cancel = ui.add_sized([80., 36.], Button::new("取消"));
                    if !dialog.focused {
                        dialog.focused = true;
                        cancel.request_focus();
                    }
                    if cancel.clicked() {
                        Some(false)
                    } else if remove.clicked() {
                        Some(true)
                    } else {
                        None
                    }
                })
                .inner
            });
        if modal.inner == Some(true) {
            if !dialog.keep_registration
                && let Err(e) = mcp::install::remove_current()
            {
                dialog.registration_failed = true;
                dialog.error = format!("未能清理部分 MCP 注册或保护规则，已暂停卸载。{e}");
                dialog.focused = false;
                return;
            }
            self.sessions.mcp.stop();
            if let Err(e) = config::clear_local_data() {
                dialog.error = format!("清理未完成，应用仍保留。{e}");
                dialog.focused = false;
                return;
            }
            self.quick = Default::default();
            self.tabs.clear();
            self.sessions = Default::default();
            self.active = None;
            self.list.clear();
            self.idx = 0;
            self.filter.clear();
            match trash_app() {
                Ok(()) => {
                    if let Some(menu) = &self.menu {
                        menu.uninstall();
                    }
                    self.menu = None;
                    self.exit.approve(c)
                }
                Err(e) => {
                    dialog.focused = false;
                    dialog.error = format!("本地数据已清理。请退出后手动移除应用。{e}");
                }
            }
        } else if modal.inner == Some(false) || modal.should_close() {
            self.uninstall = None;
        }
    }
}
