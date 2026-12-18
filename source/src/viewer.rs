use crate::theme::*;
use eframe::egui::*;
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

#[cfg(windows)]
fn render(path: &Path, page: usize) -> Option<ColorImage> {
    use std::{os::windows::process::CommandExt, process::Command};
    let program = crate::tray::preview_program().ok()?;
    let mut child = Command::new(&program)
        .current_dir(program.parent()?)
        .creation_flags(0x08000000)
        .args(["--page", &page.to_string()])
        .arg(std::path::absolute(path).ok()?)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    let image = child.stdout.take().and_then(read_bitmap);
    if child.wait().ok()?.success() {
        image
    } else {
        None
    }
}

#[cfg(any(windows, test))]
fn read_bitmap(mut input: impl std::io::Read) -> Option<ColorImage> {
    let mut header = [0; 8];
    input.read_exact(&mut header).ok()?;
    let w = u32::from_le_bytes(header[..4].try_into().ok()?) as usize;
    let h = u32::from_le_bytes(header[4..].try_into().ok()?) as usize;
    if !(1..=2400).contains(&w) || !(1..=2400).contains(&h) {
        return None;
    }
    // Convert premultiplied BGRA as it arrives, keeping just one full image.
    let mut pixels = Vec::with_capacity(w * h);
    let mut buffer = [0u8; 65536];
    while pixels.len() < w * h {
        let n = ((w * h - pixels.len()) * 4).min(buffer.len());
        input.read_exact(&mut buffer[..n]).ok()?;
        pixels.extend(
            buffer[..n]
                .chunks_exact(4)
                .map(|p| Color32::from_rgba_premultiplied(p[2], p[1], p[0], p[3])),
        );
    }
    if input.read(&mut buffer[..1]).ok()? != 0 {
        return None;
    }
    Some(ColorImage {
        size: [w, h],
        pixels,
    })
}

#[test]
fn streamed_bitmap_checks_size_and_channel_order() {
    let mut data = vec![1, 0, 0, 0, 1, 0, 0, 0, 10, 20, 30, 255];
    assert_eq!(
        read_bitmap(&data[..]).unwrap().pixels[0].to_array(),
        [30, 20, 10, 255]
    );
    assert!(read_bitmap(&data[..11]).is_none());
    data.push(0);
    assert!(read_bitmap(&data[..]).is_none());
    data[3] = 1;
    assert!(read_bitmap(&data[..]).is_none());
}

#[cfg(not(windows))]
fn render(_: &Path, _: usize) -> Option<ColorImage> {
    None
}

#[derive(Default)]
pub struct Viewer {
    key: Option<(PathBuf, usize)>,
    pending: Option<mpsc::Receiver<Option<ColorImage>>>,
    stale: bool,
    loaded: bool,
    texture: Option<TextureHandle>,
    zoom: f32,
    pan: Vec2,
}

impl Viewer {
    pub fn clear(&mut self) {
        self.key = None;
        self.texture = None;
        self.stale = self.pending.is_some();
        self.loaded = false;
        self.zoom = 1.;
        self.pan = Vec2::ZERO;
    }

    pub fn show(&mut self, ui: &mut Ui, area: Rect, path: &Path, page: usize, data: &iksap::Page) {
        if !self
            .key
            .as_ref()
            .is_some_and(|(file, n)| file == path && *n == page)
        {
            self.clear();
            self.key = Some((path.to_owned(), page));
        }
        // Keep only one renderer in flight and skip intermediate selections.
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => (),
                result => {
                    self.pending = None;
                    if !self.stale {
                        self.loaded = true;
                        self.texture = result
                            .ok()
                            .flatten()
                            .map(|img| ui.ctx().load_texture("page", img, TextureOptions::LINEAR));
                    }
                }
            }
        }
        if !self.loaded && self.pending.is_none() {
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            self.stale = false;
            let file = path.to_owned();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(render(&file, page));
                ctx.request_repaint();
            });
        }
        let canvas = Rect::from_min_max(area.min + vec2(30., 30.), area.max - Vec2::splat(12.));
        let resp = ui.interact(canvas, Id::new("artwork"), Sense::click_and_drag());
        let p = ui.painter_at(canvas);
        let Some(tex) = &self.texture else {
            if !self.loaded {
                ui.ctx().request_repaint_after(Duration::from_millis(150));
            }
            p.text(
                canvas.center(),
                Align2::CENTER_CENTER,
                if self.loaded {
                    "Preview unavailable"
                } else {
                    "Loading…"
                },
                FontId::proportional(15.),
                palette(ui.visuals().dark_mode).muted,
            );
            return;
        };
        if resp.hovered() {
            let scroll = ui.input(|i| i.raw_scroll_delta.y);
            self.zoom = (self.zoom * (scroll * 0.003).exp()).clamp(1., 5.);
        }
        if resp.double_clicked() {
            self.zoom = 1.;
        }
        if self.zoom > 1. {
            self.pan += resp.drag_delta();
            resp.on_hover_cursor(CursorIcon::Grab);
        }
        let uv = visible_uv(data);
        let size = tex.size_vec2() * uv.size();
        let size = size * (canvas.width() / size.x).min(canvas.height() / size.y) * self.zoom;
        let edge = ((size - canvas.size()) * 0.5).max(Vec2::ZERO);
        self.pan = self.pan.clamp(-edge, edge);
        let target = Rect::from_center_size(canvas.center() + self.pan, size);
        p.image(tex.id(), target, uv, WHITE);
        guides(ui.painter_at(area), canvas, target, uv, data);
    }
}

fn box_rect(target: Rect, edges: [f64; 4]) -> Rect {
    let [l, t, r, b] = edges;
    let point = |x: f64, y: f64| target.min + target.size() * vec2(x as f32, y as f32);
    Rect::from_min_max(point(l, t), point(r, b))
}

#[test]
fn boxes_follow_page_pan_and_keep_off_crop_edges() {
    let target = rect(-50., 30., 400., 200.);
    assert_eq!(
        box_rect(target, [0.25, 0.1, 0.75, 0.9]),
        rect(50., 50., 200., 160.)
    );
    assert_eq!(
        box_rect(target, [-0.5, 0., 1.5, 1.]),
        rect(-250., 30., 800., 200.)
    );
}

fn visible_uv(page: &iksap::Page) -> Rect {
    // Windows renders the intersection of CropBox and MediaBox.
    let full = rect(0., 0., 1., 1.);
    let bounds = |name| {
        page.boxes
            .iter()
            .find(|b| b.name == name)
            .map(|b| box_rect(full, b.edges))
            .filter(|r| r.is_finite() && r.is_positive())
    };
    let Some(trim) = bounds("TrimBox").filter(|r| full.contains_rect(*r)) else {
        return full;
    };
    let Some(bleed) = bounds("BleedBox") else {
        // Show a little of the actual sheet outside the cut even without a BleedBox.
        let [w, h] = page.size_mm;
        let margin = trim.size() * vec2(3. / w.max(1.) as f32, 3. / h.max(1.) as f32);
        return trim.expand2(margin).intersect(full);
    };
    // Fit the complete bleed, retaining trim if a malformed BleedBox cuts into it.
    trim.union(bleed).intersect(full)
}

#[test]
fn preview_fits_trim_and_falls_back_to_rendered_crop() {
    let mut report = iksap::inspect("tests/print.pdf").unwrap();
    let page = &mut report.pages[0];
    let full = rect(0., 0., 1., 1.);
    page.boxes.retain(|b| b.name != "BleedBox");
    let trim = page.boxes.iter_mut().find(|b| b.name == "TrimBox").unwrap();
    trim.edges = [0.125, 0.25, 0.875, 0.75];
    page.size_mm = [75., 50.];
    let uv = visible_uv(page);
    assert!((uv.left() - 0.095).abs() < 0.0001 && (uv.bottom() - 0.78).abs() < 0.0001);
    page.boxes.push(iksap::PageBox {
        name: "BleedBox",
        edges: [0., 0., 1., 1.],
    });
    assert_eq!(visible_uv(page), full);
    page.boxes.last_mut().unwrap().edges = [0.0625, 0.125, 0.9375, 0.875];
    assert_eq!(visible_uv(page), rect(0.0625, 0.125, 0.875, 0.75));
    page.boxes
        .iter_mut()
        .find(|b| b.name == "TrimBox")
        .unwrap()
        .edges[0] = -0.5;
    assert_eq!(visible_uv(page), full);
    page.boxes.retain(|b| b.name != "TrimBox");
    assert_eq!(visible_uv(page), full);
}

fn guides(p: Painter, canvas: Rect, target: Rect, uv: Rect, page: &iksap::Page) {
    let drawing = p.with_clip_rect(canvas.intersect(target).expand(0.5));
    let full_size = target.size() / uv.size();
    let full = Rect::from_min_size(target.min - full_size * uv.min.to_vec2(), full_size);
    let trim = page
        .boxes
        .iter()
        .find(|b| b.name == "TrimBox")
        .map(|b| box_rect(full, b.edges))
        .filter(|r| r.is_positive() && r.is_finite());
    let measured = trim
        .filter(|r| target.expand(0.1).contains_rect(*r))
        .unwrap_or(target);
    if let Some(trim) = trim {
        // Clip the stroke, not the rectangle, so zooming never creates false edges.
        drawing.rect_stroke(
            trim,
            0,
            (1., Color32::from_rgb(214, 55, 79)),
            StrokeKind::Inside,
        );
    }
    let ([w, h], unit) = crate::page_dimensions(page.size_mm);
    let origin = target.min.max(canvas.min) - vec2(15., 15.);
    dimension(
        &p,
        measured.left(),
        measured.right(),
        origin.y,
        format!("{w} {unit}"),
        false,
    );
    dimension(
        &p,
        measured.top(),
        measured.bottom(),
        origin.x,
        format!("{h} {unit}"),
        true,
    );
}

fn dimension(p: &Painter, start: f32, end: f32, offset: f32, value: String, vertical: bool) {
    let at = |a, b| if vertical { pos2(b, a) } else { pos2(a, b) };
    let muted = palette(p.ctx().style().visuals.dark_mode).muted;
    let label = p.layout_no_wrap(value, FontId::monospace(13.), muted);
    let half = label.size() * 0.5;
    let center = (start + end) * 0.5;
    let gap = half.x + 8.;
    if end - start > gap * 2. + 6. {
        for (edge, inner) in [(start, center - gap), (end, center + gap)] {
            line(
                p,
                at(edge, offset),
                at(inner, offset),
                Color32::from_gray(174),
            );
            line(
                p,
                at(edge, offset - 4.),
                at(edge, offset + 4.),
                Color32::from_gray(174),
            );
        }
    }
    let pos = at(
        if vertical {
            center + half.x
        } else {
            center - half.x
        },
        offset - half.y,
    );
    let angle = if vertical {
        -std::f32::consts::FRAC_PI_2
    } else {
        0.
    };
    p.add(epaint::TextShape::new(pos, label, muted).with_angle(angle));
}
