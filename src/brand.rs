use crate::config::Engine::{self, *};
use eframe::egui::*;

pub struct Brand {
    pub mark: TextureHandle,
    logos: [TextureHandle; 4],
}
const KINDS: [Engine; 4] = [Postgres, ClickHouse, MongoDB, TDengine];
fn texture(c: &Context, name: &str, png: &[u8]) -> TextureHandle {
    let bitmap = image::load_from_memory(png)
        .expect("bundled logo")
        .into_rgba8();
    let size = [bitmap.width() as usize, bitmap.height() as usize];
    c.load_texture(
        name,
        ColorImage::from_rgba_unmultiplied(size, bitmap.as_raw()),
        TextureOptions::LINEAR,
    )
}
pub fn canvas(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(39, 40, 46)
    } else {
        Color32::from_rgb(237, 238, 241)
    }
}

pub fn table_header(ui: &Ui, rect: Rect) {
    let ink = muted(ui);
    ui.painter()
        .rect_filled(rect, 4., ink.gamma_multiply(0.055));
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        Stroke::new(1_f32, ink.gamma_multiply(0.14)),
    );
}

pub fn accent(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(176, 177, 255)
    } else {
        Color32::from_rgb(85, 81, 184)
    }
}
pub fn muted(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(174, 175, 188)
    } else {
        Color32::from_rgb(100, 102, 117)
    }
}

pub fn shadow(dark: bool, y: i8, blur: u8, opacity: u8) -> epaint::Shadow {
    epaint::Shadow {
        offset: [0, y],
        blur,
        spread: 0,
        color: Color32::from_black_alpha(if dark {
            opacity.saturating_mul(2)
        } else {
            opacity
        }),
    }
}

impl Brand {
    pub fn new(c: &Context) -> Self {
        Self {
            mark: texture(c, "OCE", ICON),
            logos: [
                texture(c, "PG", include_bytes!("../assets/pg.png")),
                texture(c, "CH", include_bytes!("../assets/ch.png")),
                texture(c, "Mongo", include_bytes!("../assets/mongo.png")),
                texture(c, "TD", include_bytes!("../assets/td.png")),
            ],
        }
    }
    pub fn logo(&self, engine: Engine, size: f32) -> Image<'static> {
        let index = match engine {
            Postgres => 0,
            ClickHouse => 1,
            MongoDB => 2,
            TDengine => 3,
        };
        let image = Image::new((self.logos[index].id(), Vec2::splat(size)));
        match engine {
            TDengine => image
                .bg_fill(Color32::from_rgb(229, 240, 255))
                .corner_radius(5.),
            ClickHouse => image.corner_radius(5.),
            _ => image,
        }
    }
    pub fn hero(&self, ui: &mut Ui) {
        ui.image((self.mark.id(), Vec2::splat(90.)));
    }
    pub fn choices(&self, ui: &mut Ui, current: Option<Engine>) -> Option<Engine> {
        let compact = current.is_some();
        let size = if compact {
            vec2(118., 48.)
        } else {
            vec2(114., 92.)
        };
        let (area, _) = ui.allocate_exact_size(vec2(size.x * 4. + 24., size.y), Sense::hover());
        let mut choice = None;
        for (i, kind) in KINDS.into_iter().enumerate() {
            let tile = Rect::from_min_size(area.min + vec2(i as f32 * (size.x + 8.), 0.), size);
            let id = ui.id().with(("engines", i));
            let r = ui
                .interact(tile, id, Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, kind.title()));
            let selected = current == Some(kind);
            let over = ui
                .ctx()
                .animate_bool_with_time(id.with("lift"), r.hovered(), 0.14);
            let active = ui
                .ctx()
                .animate_bool_with_time(id.with("select"), selected, 0.16);
            let tile = tile.translate(vec2(0., -2. * over));
            let base = if ui.visuals().dark_mode {
                Color32::from_rgb(55, 56, 64)
            } else {
                ui.visuals().panel_fill
            };
            let blue = accent(ui);
            let edge = muted(ui)
                .gamma_multiply(0.15)
                .lerp_to_gamma(blue, active.max(over * 0.7));
            ui.painter().rect(
                tile,
                11.,
                base.lerp_to_gamma(blue, 0.09 * active + 0.05 * over),
                Stroke::new(1. + active * 0.6, edge),
                StrokeKind::Inside,
            );
            let icon_size = if compact { 22. } else { 34. };
            self.logo(kind, icon_size).paint_at(
                ui,
                Rect::from_center_size(
                    if compact {
                        tile.left_center() + vec2(20., 0.)
                    } else {
                        tile.center() - vec2(0., 11.)
                    },
                    Vec2::splat(icon_size + over * 2.),
                ),
            );
            ui.painter().text(
                if compact {
                    tile.left_center() + vec2(36., 0.)
                } else {
                    tile.center_bottom() - vec2(0., 19.)
                },
                if compact {
                    Align2::LEFT_CENTER
                } else {
                    Align2::CENTER_CENTER
                },
                kind.title(),
                FontId::proportional(if compact { 13. } else { 14. }),
                if selected {
                    blue
                } else {
                    ui.visuals().strong_text_color()
                },
            );

            if r.clicked() {
                choice = Some(kind)
            }
        }
        choice
    }
}

pub fn table_icon(ui: &Ui, pos: Pos2) {
    let p = ui.painter();
    let stroke = Stroke::new(1.2_f32, muted(ui));
    let rect = Rect::from_center_size(pos, vec2(14., 12.));
    p.rect_stroke(rect, 2., stroke, StrokeKind::Inside);
    p.hline(rect.x_range(), rect.top() + 4., stroke);
    p.vline(rect.left() + 5., rect.top() + 4.0..=rect.bottom(), stroke);
}

pub const ICON: &[u8] = include_bytes!("../assets/oce.png");

#[cfg(all(target_os = "macos", feature = "mirror"))]
pub fn native_window() -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    let app = objc2_app_kit::NSApplication::sharedApplication(objc2::MainThreadMarker::new()?);
    app.windows()
        .iter()
        .find(|w| w.title().to_string() == "OCE")
}
