use crate::theme::*;
use eframe::egui::*;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

#[cfg(windows)]
fn render(path: &Path, page: usize) -> Option<ColorImage> {
    use std::{os::windows::process::CommandExt, process::Command};
    if crate::raster::is_webp(path) {
        if let Some(image) = crate::raster::webp_preview(path) {
            return Some(image);
        }
    }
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
    let image = read_frame(&mut input)?;
    (input.read(&mut [0]).ok()? == 0).then_some(image)
}

pub fn read_frame(mut input: impl std::io::Read) -> Option<ColorImage> {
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

type Key = (PathBuf, usize, Option<String>);
type Stamp = (std::time::SystemTime, u64);
pub type PageRef<'a> = (&'a Path, usize, Option<&'a str>);

pub enum Geometry<'a> {
    Pdf(&'a iksap::Page),
    Raster(&'a crate::raster::Raster),
    Board(Option<[f64; 2]>, &'a str),
}

fn matches(key: &Key, page: PageRef<'_>) -> bool {
    key.0 == page.0 && key.1 == page.1 && key.2.as_deref() == page.2
}

fn stamp(path: &Path) -> Option<Stamp> {
    let info = path.metadata().ok()?;
    Some((info.modified().ok()?, info.len()))
}

struct Cached {
    key: Key,
    stamp: Option<Stamp>,
    texture: Option<TextureHandle>,
    pixels: Option<Arc<ColorImage>>,
}

struct Job {
    key: Key,
    result: mpsc::Receiver<(Option<Stamp>, Option<ColorImage>)>,
    discard: bool,
}

#[derive(Default)]
pub struct Viewer {
    key: Option<Key>,
    session: Arc<Mutex<Option<crate::design::Session>>>,
    cache: Vec<Cached>,
    pending: Vec<Job>,
    meter: crate::meter::Meter,
    pub wheel_pages: bool,
    pub hide_boxes: bool,
    pub highlight: Option<crate::review::Highlight>,
    pub alternate: bool,
    pub zoom: f32,
    pan: Vec2,
}

impl Viewer {
    #[cfg(test)]
    pub fn mock_page(&mut self, ctx: &Context, path: &Path) {
        let pixels = Arc::new(ColorImage::new([2, 2], Color32::from_rgb(0, 255, 255)));
        let texture = ctx.load_texture(
            "test",
            ImageData::Color(pixels.clone()),
            TextureOptions::LINEAR,
        );
        let key = (path.to_path_buf(), 0, None);
        self.key = Some(key.clone());
        self.zoom = 1.;
        self.store(Cached {
            key,
            stamp: None,
            texture: Some(texture),
            pixels: Some(pixels),
        });
    }

    pub fn clear(&mut self) {
        if self.key.as_ref().is_some_and(|k| k.2.is_some()) {
            self.session = Default::default();
        }
        self.meter = Default::default();
        self.key = None;
        self.cache.clear();
        // Let existing processes finish without starting an unbounded number of new ones.
        for job in &mut self.pending {
            job.discard = true;
        }
    }

    fn find(&self, page: PageRef<'_>) -> Option<usize> {
        self.cache
            .iter()
            .position(|entry| matches(&entry.key, page))
    }

    // Borrow only default-layer renders; grid tiles must not pin full-size textures.
    pub fn cached_texture(&self, path: &Path, page: usize) -> Option<&TextureHandle> {
        self.cache[self.find((path, page, None))?].texture.as_ref()
    }

    fn store(&mut self, entry: Cached) {
        const LIMIT: usize = 96 * 1024 * 1024;
        self.cache.push(entry);
        while self.cache.len() > 10
            || self
                .cache
                .iter()
                .filter_map(|e| e.texture.as_ref())
                .map(|texture| texture.byte_size())
                .sum::<usize>()
                > LIMIT
        {
            let oldest = self
                .cache
                .iter()
                .position(|e| Some(&e.key) != self.key.as_ref())
                .unwrap();
            self.cache.remove(oldest);
        }
    }

    fn request(&mut self, ctx: &Context, page: PageRef<'_>) {
        if self.pending.len() >= 2
            || self
                .pending
                .iter()
                .any(|j| !j.discard && matches(&j.key, page))
        {
            return;
        }
        let key = (page.0.to_owned(), page.1, page.2.map(str::to_owned));
        let (file, index, bits) = key.clone();
        let session = self.session.clone();
        let alternate = self.alternate;
        let (tx, result) = mpsc::channel();
        self.pending.push(Job {
            key,
            result,
            discard: false,
        });
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let before = stamp(&file);
            let image = if let Some(bits) = bits {
                let mut handle = session.lock().unwrap();
                if handle.is_none() {
                    *handle = crate::design::Session::open(&file, alternate);
                }
                let result = handle.as_mut().and_then(|doc| doc.render(index, &bits));
                if result.is_none() {
                    *handle = None;
                }
                result
            } else {
                render(&file, index)
            };
            let _ = tx.send((before, image));
            ctx.request_repaint();
        });
    }

    fn prepare(&mut self, ctx: &Context, page: PageRef<'_>, neighbors: [Option<PageRef<'_>>; 2]) {
        if !self.key.as_ref().is_some_and(|k| matches(k, page)) {
            if self
                .key
                .as_ref()
                .is_some_and(|k| k.0 != page.0 && k.2.is_some())
            {
                self.session = Default::default();
            }
            if !self
                .key
                .as_ref()
                .is_some_and(|k| k.0 == page.0 && k.1 == page.1)
            {
                self.zoom = 1.;
                self.pan = Vec2::ZERO;
            }
            self.key = Some((page.0.to_owned(), page.1, page.2.map(str::to_owned)));
            if let Some(i) = self.find(page) {
                let entry = self.cache.remove(i);
                if entry.texture.is_some() && entry.stamp.is_some() && entry.stamp == stamp(page.0)
                {
                    self.cache.push(entry);
                }
            }
        }
        for i in (0..self.pending.len()).rev() {
            let result = match self.pending[i].result.try_recv() {
                Err(mpsc::TryRecvError::Empty) => continue,
                other => other.unwrap_or_default(),
            };
            let job = self.pending.swap_remove(i);
            if job.discard {
                continue;
            }
            let (before, image) = result;
            if before.is_some() && stamp(&job.key.0) != before {
                continue;
            }
            let pixels = image.map(Arc::new);
            let texture = pixels.as_ref().map(|img| {
                ctx.load_texture(
                    "page",
                    ImageData::Color(img.clone()),
                    TextureOptions::LINEAR,
                )
            });
            self.store(Cached {
                key: job.key,
                stamp: before,
                pixels,
                texture,
            });
        }
        if self.find(page).is_none() {
            self.request(ctx, page);
        } else if self.pending.is_empty() {
            if let Some(next) = neighbors
                .into_iter()
                .flatten()
                .find(|&p| self.find(p).is_none())
            {
                self.request(ctx, next);
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        page: PageRef<'_>,
        data: Geometry<'_>,
        neighbors: [Option<PageRef<'_>>; 2],
    ) {
        let pdf = matches!(data, Geometry::Pdf(_) | Geometry::Board(_, "PDF"));
        let cmyk = pdf
            || matches!(data, Geometry::Board(_, "CMYK"))
            || matches!(data, Geometry::Raster(image) if image.cmyk);
        let bar = rect(area.left(), area.bottom() - 22., area.width(), 22.);
        let area = Rect::from_min_max(area.min, area.max - vec2(0., 24.));
        if !self.key.as_ref().is_some_and(|k| matches(k, page)) {
            self.meter = Default::default();
        }
        self.meter.update();
        self.prepare(ui.ctx(), page, neighbors);
        let canvas = Rect::from_min_max(area.min + vec2(30., 30.), area.max - Vec2::splat(12.));
        let resp = ui.interact(canvas, Id::new("artwork"), Sense::click_and_drag());
        let p = ui.painter_at(canvas);
        let entry = self.find(page).map(|i| &self.cache[i]);
        let Some(tex) = entry.and_then(|e| e.texture.as_ref()) else {
            if entry.is_none() {
                ui.ctx().request_repaint_after(Duration::from_millis(150));
            }
            p.text(
                canvas.center(),
                Align2::CENTER_CENTER,
                if entry.is_some() {
                    "Preview unavailable"
                } else {
                    "Loading…"
                },
                FontId::proportional(15.),
                palette(ui.visuals().dark_mode).muted,
            );
            return;
        };
        let pointer = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|pos| canvas.contains(*pos) && !ui.memory(|m| m.any_popup_open()));
        if pointer.is_some() {
            let scroll = ui.input(|i| {
                if self.wheel_pages && !i.modifiers.ctrl {
                    0.
                } else {
                    i.raw_scroll_delta.y
                }
            });
            self.zoom = (self.zoom * (scroll * 0.003).exp()).clamp(1., 5.);
        }
        if ui.input(|i| {
            i.key_pressed(eframe::egui::Key::Plus) || i.key_pressed(eframe::egui::Key::Equals)
        }) {
            self.zoom = (self.zoom + 0.5).min(5.);
        }
        if ui.input(|i| i.key_pressed(eframe::egui::Key::Minus)) {
            self.zoom = (self.zoom - 0.5).max(1.);
        }
        if resp.double_clicked() {
            self.zoom = 1.;
        }
        if self.zoom > 1. {
            self.pan += resp.drag_delta();
            if resp.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
        }
        let uv = match data {
            Geometry::Pdf(page) => visible_uv(page),
            Geometry::Board(..) | Geometry::Raster(_) => rect(0., 0., 1., 1.),
        };
        let size = tex.size_vec2() * uv.size();
        let size = size * (canvas.width() / size.x).min(canvas.height() / size.y) * self.zoom;
        let edge = ((size - canvas.size()) * 0.5).max(Vec2::ZERO);
        self.pan = self.pan.clamp(-edge, edge);
        let target = Rect::from_center_size(canvas.center() + self.pan, size);
        p.image(tex.id(), target, uv, WHITE);
        let sample = pointer.filter(|pos| target.contains(*pos)).and_then(|pos| {
            if !resp.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            }
            Some((source_uv(target, uv, pos), entry?.pixels.as_deref()?))
        });
        if pdf && sample.is_some() {
            let spots = match data {
                Geometry::Pdf(p) => p.artwork.as_ref().map_or(true, |a| {
                    a.checks.incomplete
                        || a.checks.colors.iter().any(|name| {
                            name.starts_with("Spot · ") || name.starts_with("DeviceN · ")
                        })
                }),
                Geometry::Board(_, mode) => mode == "PDF",
                Geometry::Raster(_) => false,
            };
            self.meter.sample_page(ui.ctx(), page, spots);
        }
        self.meter.draw(ui, bar, sample, cmyk);
        if let Geometry::Pdf(sheet) = data {
            use crate::review::Highlight;
            if let Some(texture) = self.meter.overlay(ui.ctx(), page, sheet, self.highlight) {
                p.image(texture, target, uv, WHITE);
            }
            if let Some(which @ (Highlight::Bounds | Highlight::Bleed)) = self.highlight {
                let full_size = target.size() / uv.size();
                let full =
                    Rect::from_min_size(target.min - full_size * uv.min.to_vec2(), full_size);
                let name = if which == Highlight::Bleed {
                    "BleedBox"
                } else {
                    sheet.size_source
                };
                if let Some(edges) = sheet.boxes.iter().find(|b| b.name == name) {
                    let r = box_rect(full, edges.edges);
                    if r.is_positive() && r.is_finite() {
                        let ink = Color32::from_rgb(240, 26, 74);
                        p.rect_stroke(r, 0, (5., WHITE), StrokeKind::Inside);
                        p.rect_stroke(r, 0, (3., ink), StrokeKind::Inside);
                        if which == Highlight::Bleed
                            && let Some(bleed) = sheet.bleed_mm
                        {
                            let corners = [
                                r.left_top(),
                                r.right_top(),
                                r.right_bottom(),
                                r.left_bottom(),
                            ];
                            for (i, value) in bleed.iter().enumerate() {
                                if *value <= 0. {
                                    p.line_segment([corners[(i + 3) % 4], corners[i]], (8., ink));
                                }
                            }
                        }
                    }
                }
            }
        }
        if self.hide_boxes {
            return;
        }
        match data {
            Geometry::Pdf(page) => guides(ui.painter_at(area), canvas, target, uv, page),
            Geometry::Board(Some(size), _) => measurements(
                ui.painter_at(area),
                canvas,
                target,
                target,
                crate::page_dimensions(size),
            ),
            Geometry::Raster(image) => measurements(
                ui.painter_at(area),
                canvas,
                target,
                target,
                (image.pixels.map(|v| v.to_string()), "px"),
            ),
            Geometry::Board(None, _) => {}
        }
    }
}

fn source_uv(target: Rect, uv: Rect, pos: Pos2) -> Pos2 {
    uv.min + ((pos - target.min) / target.size()) * uv.size()
}

#[test]
fn sample_uses_cropped_zoomed_and_panned_page() {
    let uv = source_uv(
        rect(-50., -50., 300., 200.),
        rect(0.1, 0.2, 0.8, 0.6),
        pos2(25., 50.),
    );
    assert!((uv.x - 0.3).abs() < 0.0001 && (uv.y - 0.5).abs() < 0.0001);
}

#[test]
fn design_frames_and_visibility_are_independent() {
    let path = Path::new("two.ai");
    let key = (path.to_owned(), 0, Some("01".to_string()));
    assert!(matches(&key, (path, 0, Some("01"))));
    assert!(!matches(&key, (path, 0, Some("11"))));
    assert!(!matches(&key, (path, 1, Some("01"))));
    let data = [1, 0, 0, 0, 1, 0, 0, 0, 1, 2, 3, 255].repeat(2);
    let mut frames = data.as_slice();
    assert!(read_frame(&mut frames).is_some());
    assert!(read_frame(&mut frames).is_some());
    assert!(frames.is_empty());
}

#[test]
fn returning_to_a_page_reuses_its_texture_and_resets_zoom() {
    let ctx = Context::default();
    let path = Path::new("tests/print.pdf");
    let mut viewer = Viewer::default();
    for page in 0..2 {
        let texture = ctx.load_texture(
            "page",
            ColorImage::new([2, 2], WHITE),
            TextureOptions::LINEAR,
        );
        viewer.store(Cached {
            key: (path.into(), page, None),
            stamp: stamp(path),
            pixels: None,
            texture: Some(texture),
        });
    }
    let original = viewer.cache[0].texture.as_ref().unwrap().id();
    for page in [0, 1, 0] {
        viewer.zoom = 3.;
        viewer.prepare(
            &ctx,
            (path, page, None),
            [Some((path, 1 - page, None)), None],
        );
        assert!(viewer.pending.is_empty());
        assert_eq!(viewer.zoom, 1.);
    }
    assert_eq!(
        viewer.cache.last().unwrap().texture.as_ref().unwrap().id(),
        original
    );
    for i in 2..16 {
        viewer.store(Cached {
            key: (path.into(), i, None),
            stamp: None,
            pixels: None,
            texture: None,
        });
    }
    assert_eq!(viewer.cache.len(), 10);
    assert!(viewer.find((path, 0, None)).is_some());
    viewer.clear();
    assert!(viewer.cache.is_empty());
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
    measurements(
        p,
        canvas,
        target,
        measured,
        crate::page_dimensions(page.size_mm),
    );
}

fn measurements(
    p: Painter,
    canvas: Rect,
    target: Rect,
    measured: Rect,
    ([w, h], unit): ([String; 2], &str),
) {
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
