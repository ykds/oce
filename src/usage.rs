use crate::brand;
use eframe::egui::*;
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Monitor {
    previous: Option<(Instant, Option<f64>)>,
    cpu: String,
    memory: String,
}

#[cfg(target_os = "windows")]
unsafe extern "C" {
    fn oce_cpu() -> f64;
    fn oce_memory() -> u64;
}
#[cfg(target_os = "windows")]
fn cpu_seconds() -> Option<f64> {
    let value = unsafe { oce_cpu() };
    (value >= 0.).then_some(value)
}
#[cfg(target_os = "windows")]
fn footprint() -> Option<u64> {
    let value = unsafe { oce_memory() };
    (value > 0).then_some(value)
}
#[cfg(target_os = "macos")]
use std::mem::MaybeUninit;
#[cfg(target_os = "macos")]
fn cpu_seconds() -> Option<f64> {
    let mut time = MaybeUninit::<libc::timespec>::uninit();
    // SAFETY: clock_gettime initializes the timespec on success.
    unsafe {
        if libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, time.as_mut_ptr()) != 0 {
            return None;
        }
        let time = time.assume_init();
        Some(time.tv_sec as f64 + time.tv_nsec as f64 * 1e-9)
    }
}

#[cfg(target_os = "macos")]
fn footprint() -> Option<u64> {
    let mut info = MaybeUninit::<libc::rusage_info_v0>::uninit();
    // SAFETY: the flavor specifies the exact output layout for this opaque buffer.
    unsafe {
        if libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V0,
            info.as_mut_ptr().cast(),
        ) != 0
        {
            return None;
        }
        Some(info.assume_init().ri_phys_footprint)
    }
}

fn percent(old: f64, new: f64, elapsed: f64) -> Option<f64> {
    (elapsed > 0. && new >= old).then(|| (new - old) * 100. / elapsed)
}

impl Monitor {
    fn update(&mut self, now: Instant) -> Duration {
        if let Some((last, _)) = self.previous {
            let elapsed = now.duration_since(last);
            if elapsed < INTERVAL {
                return INTERVAL - elapsed;
            }
        }
        let current = cpu_seconds();
        self.cpu = self
            .previous
            .replace((now, current))
            .and_then(|(last, old)| percent(old?, current?, now.duration_since(last).as_secs_f64()))
            .map_or_else(|| "—".into(), |p| format!("{p:.1}%"));
        self.memory = match footprint() {
            Some(n) if n >= 1_000_000_000 => format!("{:.2} GB", n as f64 / 1e9),
            Some(n) => format!("{:.0} MB", n as f64 / 1e6),
            None => "—".into(),
        };
        INTERVAL
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if ui.input(|i| i.viewport().minimized == Some(true)) {
            self.previous = None;
        } else {
            ui.ctx().request_repaint_after(self.update(Instant::now()));
        }
        let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.), Sense::hover());
        let p = ui.painter();
        let muted = brand::muted(ui);
        let y = r.center().y;
        let mid = r.center().x - 4.;
        p.vline(
            mid,
            y - 6. ..=y + 6.,
            Stroke::new(1_f32, muted.gamma_multiply(0.28)),
        );
        let mint = if ui.visuals().dark_mode {
            Color32::from_rgb(113, 211, 188)
        } else {
            Color32::from_rgb(20, 134, 115)
        };
        for (x, label, value, color) in [
            (r.left() + 8., "CPU", &self.cpu, brand::accent(ui)),
            (mid + 12., "MEM", &self.memory, mint),
        ] {
            p.circle_filled(pos2(x, y), 3., color);
            p.text(
                pos2(x + 9., y),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(11.5),
                muted,
            );
            p.text(
                pos2(x + 42., y),
                Align2::LEFT_CENTER,
                value,
                FontId::monospace(12.),
                ui.visuals().text_color(),
            );
        }
        response.on_hover_text("OCE 进程 · 每 2 秒更新一次\nCPU 为采样期间的平均占用，单核满载为 100%\nMEM 为当前进程的物理内存占用");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_uses_elapsed_time_and_can_span_multiple_cores() {
        assert_eq!(percent(1., 1.25, 2.), Some(12.5));
        assert_eq!(percent(1., 4., 2.), Some(150.));
        assert_eq!(percent(1., 0., 2.), None);
        assert_eq!(percent(1., 1., 0.), None);
    }

    #[test]
    fn samples_are_throttled_and_read_the_current_process() {
        let mut monitor = Monitor::default();
        let start = Instant::now();
        monitor.update(start);
        assert_eq!(monitor.cpu, "—");
        assert!(monitor.memory.ends_with(" MB") || monitor.memory.ends_with(" GB"));
        monitor.update(start + INTERVAL / 2);
        assert_eq!(monitor.cpu, "—");
        monitor.update(start + INTERVAL);
        assert!(monitor.cpu.ends_with('%'));
    }
}
