use eframe::egui::*;
use std::time::Duration;

const STEP: f32 = 10.5;
const WAVE_FRAME: f64 = 1. / 12.;

#[derive(Default)]
pub struct Backdrop {
    next: f64,
    shape: Option<Shape>,
}

impl Backdrop {
    pub fn reset(&mut self) {
        if self.shape.is_some() {
            *self = Self::default();
        }
    }

    pub fn paint(&mut self, ui: &Ui, center: Pos2) {
        let (now, focused, predicted, hide) = ui.input(|i| {
            (
                i.time,
                i.focused,
                f64::from(i.predicted_dt),
                !i.raw.hovered_files.is_empty()
                    || i.viewport().close_requested()
                    || i.viewport().minimized == Some(true),
            )
        });
        if hide {
            self.reset();
            return;
        }
        // Reuse a single mesh between ticks, even on high polling rate mice.
        if now >= self.next {
            if !motion_enabled() {
                self.reset();
                return;
            }
            let dark = ui.visuals().dark_mode;
            let mut mesh = Mesh::default();
            waves(&mut mesh, now, center, dark);
            self.shape = Some(Shape::mesh(mesh));
            self.next = now + WAVE_FRAME;
        }
        if let Some(shape) = &self.shape {
            ui.painter().add(shape.clone());
        }
        if focused {
            // egui subtracts predicted_dt. An early wakeup would only redraw the cached mesh.
            let delay = (self.next - now).max(0.) + predicted;
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(delay));
        }
    }
}

// Bound the raster area independently of the display resolution.
fn waves(mesh: &mut Mesh, now: f64, center: Pos2, dark: bool) {
    let t = now as f32;
    let span = (center.x * 0.71).min(425.);
    let height = (center.y * 0.225).min(88.);
    if span < STEP || height < STEP {
        return;
    }
    for (side, band, speed, phase) in [
        (-1., -0.51, 0.15, 0.9),
        (1., 0.51, 0.12, 1.5),
        (1., 0., 0.10, 2.7),
    ] {
        let cx = center.x * (1. + side * 0.76 * (speed * t + phase).sin());
        let cy = center.y * (1. + band + 0.13 * (0.26 * t + phase).sin());
        for x in ((cx - span).max(0.) / STEP).ceil() as i32
            ..=((cx + span).min(center.x * 2.) / STEP) as i32
        {
            let px = x as f32 * STEP;
            let dx = (px - cx) / span;
            let angle = px * 0.011 + side * t * 0.72 + phase;
            let line = cy + height * (0.59 * angle.sin() + 0.23 * (1.7 * angle + t * 0.4).sin());
            let strength = 0.56 * (1. - dx * dx).powi(2);
            for y in ((line - height) / STEP).ceil() as i32..=((line + height) / STEP) as i32 {
                let dy = (y as f32 * STEP - line) / height;
                dot(mesh, center, dark, x, y, strength * (1. - dy * dy).powi(2));
            }
        }
    }
}

fn dot(mesh: &mut Mesh, center: Pos2, dark: bool, x: i32, y: i32, strength: f32) {
    // Keep the grain stable as each wave passes through the grid.
    let seed = (x as u32).wrapping_mul(137) ^ (y as u32).wrapping_mul(283);
    let grain = ((seed.wrapping_mul(2654435761) >> 24) as f32) / 255.;
    let point = pos2(x as f32 * STEP, y as f32 * STEP);
    let controls = Rect::from_center_size(center, vec2(260., 84.));
    let mask = (controls.distance_to_pos(point) / 45.).clamp(0., 1.);
    let intensity = strength * mask * (0.25 + grain * 0.75);
    let alpha = (intensity * 60.) as u8;
    if alpha < 2 {
        return;
    }
    let color = if dark {
        // Match black's opacity when egui blends in gamma space.
        Color32::from_rgba_premultiplied(alpha, alpha, alpha, alpha)
    } else {
        Color32::from_black_alpha(alpha)
    };
    let size = 1. + 3. * intensity.sqrt();
    mesh.add_colored_rect(Rect::from_center_size(point, Vec2::splat(size)), color);
}

#[cfg(windows)]
fn motion_enabled() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut i32, flags: u32) -> i32;
    }
    let mut enabled = 1;
    // SPI_GETCLIENTAREAANIMATION follows Windows' Animation effects preference.
    unsafe {
        SystemParametersInfoW(0x1042, 0, &mut enabled, 0);
    }
    enabled != 0
}

#[cfg(not(windows))]
fn motion_enabled() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_invert_with_theme() {
        let mut light = Mesh::default();
        let mut dark = Mesh::default();
        let center = pos2(640., 400.);
        waves(&mut light, 1., center, false);
        waves(&mut dark, 1., center, true);
        assert_eq!(light.vertices.len(), dark.vertices.len());
        for (a, b) in light.vertices.iter().zip(&dark.vertices) {
            assert_eq!(a.pos, b.pos);
            assert_eq!(a.color.a(), b.color.a());
            assert_eq!(b.color.r(), b.color.a());
        }
    }

    #[test]
    fn waves_move_without_input_and_avoid_controls() {
        for center in [pos2(480., 300.), pos2(1920., 1080.)] {
            let mut first = Mesh::default();
            let mut later = Mesh::default();
            waves(&mut first, 0., center, false);
            waves(&mut later, 2., center, false);
            assert_ne!(first.calc_bounds(), later.calc_bounds());
            for mesh in [first, later] {
                assert!(mesh.vertices.len() < 4200 * 4);
                assert!(mesh.vertices.iter().any(|v| v.pos.y < center.y));
                assert!(mesh.vertices.iter().any(|v| v.pos.y > center.y));
                let buttons = Rect::from_center_size(center, vec2(250., 72.));
                assert!(
                    mesh.vertices
                        .iter()
                        .all(|v| !buttons.contains(v.pos) && v.color.a() < 34)
                );
            }
        }
    }
}
