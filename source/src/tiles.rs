use crate::theme::*;
use eframe::egui::*;
use std::{path::PathBuf, sync::mpsc, time::Duration};

#[derive(Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum View {
    #[default]
    Table,
    Medium,
    Large,
}

impl View {
    pub fn buttons(&mut self, ui: &mut Ui, x: f32, colors: &Palette) -> bool {
        let old = *self;
        for (i, (mode, hint)) in [
            (Self::Table, "Details"),
            (Self::Medium, "Medium icons"),
            (Self::Large, "Large icons"),
        ]
        .into_iter()
        .enumerate()
        {
            let at = pos2(x + 54. + i as f32 * 23., 38.);
            let r = Rect::from_center_size(at, Vec2::splat(22.));
            let resp = ui
                .interact(r, ui.id().with(("view", i)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                *self = mode;
            }
            let p = ui.painter();
            if resp.hovered() || mode == *self {
                p.rect_filled(r, 5, colors.grey);
            }
            let color = if resp.hovered() || mode == *self {
                colors.status[1].text
            } else {
                colors.muted
            };
            let n = if mode == Self::Large { 2 } else { 3 };
            let cols = if mode == Self::Table { 1 } else { n };
            for row in 0..n {
                for col in 0..cols {
                    let w = 14. / cols as f32;
                    let h = 14. / n as f32;
                    p.rect_filled(
                        rect(
                            at.x - 6. + col as f32 * w,
                            at.y - 6. + row as f32 * h,
                            w - 2.,
                            h - 2.,
                        ),
                        1,
                        color,
                    );
                }
            }
            resp.on_hover_text(hint);
        }
        old != *self
    }
    pub fn layout(self, width: f32) -> (usize, f32) {
        match self {
            Self::Table => (1, 0.),
            Self::Medium => (((width / 90.) as usize).max(1), 100.),
            Self::Large => (((width / 190.) as usize).max(1), 208.),
        }
    }
}

type Key = (PathBuf, usize);
const UPLOADS_PER_FRAME: usize = 2;
const MAX_PENDING: usize = 6;
const EDGE: usize = 224;
const SIDE: usize = 4;
const ATLAS: usize = EDGE * SIDE;
const CAPACITY: usize = 128;

#[derive(Clone, Copy)]
struct Tile {
    id: TextureId,
    size: Vec2,
    uv: Rect,
}

// Each sheet holds 16 images. Updating a slot leaves its neighbours untouched.
fn upload(
    ctx: &Context,
    sheets: &mut Vec<TextureHandle>,
    slot: usize,
    img: ColorImage,
) -> Option<Tile> {
    let [w, h] = img.size;
    if w == 0 || h == 0 || w > EDGE || h > EDGE {
        return None;
    }
    let sheet = slot / (SIDE * SIDE);
    while sheets.len() <= sheet {
        sheets.push(ctx.load_texture(
            "tiles",
            ColorImage::new([ATLAS; 2], Color32::TRANSPARENT),
            TextureOptions::LINEAR,
        ));
    }
    let texture = &mut sheets[sheet];
    let x = slot % SIDE * EDGE;
    let y = slot / SIDE % SIDE * EDGE;
    texture.set_partial([x, y], img, TextureOptions::LINEAR);
    // Sample within the outer pixel centres so linear filtering never bleeds across slots.
    let origin = pos2(x as f32, y as f32);
    let size = vec2(w as f32, h as f32);
    let uv = Rect::from_min_max(
        (origin + Vec2::splat(0.5)) / ATLAS as f32,
        (origin + size - Vec2::splat(0.5)) / ATLAS as f32,
    );
    Some(Tile {
        id: texture.id(),
        size,
        uv,
    })
}

#[derive(Default)]
pub struct TileBatch {
    meshes: Vec<Mesh>,
    arrows: Vec<Shape>,
}

impl TileBatch {
    fn add(&mut self, tile: Tile, area: Rect) {
        let size = tile.size * (area.size() / tile.size).min_elem();
        let mesh = match self.meshes.iter().position(|m| m.texture_id == tile.id) {
            Some(i) => &mut self.meshes[i],
            None => {
                self.meshes.push(Mesh::with_texture(tile.id));
                self.meshes.last_mut().unwrap()
            }
        };
        mesh.add_rect_with_uv(
            Rect::from_center_size(area.center(), size),
            tile.uv,
            Color32::WHITE,
        );
    }

    pub fn paint(self, p: &Painter) {
        for mesh in self.meshes {
            p.add(Shape::mesh(mesh));
        }
        p.extend(self.arrows);
    }
}
type Job = (Key, mpsc::Sender<Option<ColorImage>>, std::sync::Weak<()>);
struct Pending {
    key: Key,
    result: mpsc::Receiver<Option<ColorImage>>,
    _live: std::sync::Arc<()>,
    visible: bool,
}

#[derive(Default)]
pub struct Thumbs {
    cache: std::collections::VecDeque<(Key, usize, Option<Tile>)>,
    sheets: Vec<TextureHandle>,
    pending: Vec<Pending>,
    workers: [Option<mpsc::Sender<Job>>; 2],
    next: usize,
}

impl Thumbs {
    pub fn poll(&mut self, ctx: &Context) {
        let mut budget = UPLOADS_PER_FRAME;
        self.pending.retain_mut(|job| {
            job.visible = false;
            if budget == 0 {
                return true;
            }
            let result = match job.result.try_recv() {
                Ok(image) => image,
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(_) => return false,
            };
            let slot = if self.cache.len() == CAPACITY {
                self.cache.pop_back().unwrap().1
            } else {
                self.cache.len()
            };
            let texture = result.and_then(|img| {
                budget -= 1;
                upload(ctx, &mut self.sheets, slot, img)
            });
            self.cache.push_front((job.key.clone(), slot, texture));
            false
        });
        if budget == 0 && !self.pending.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    pub fn finish_frame(&mut self, ctx: &Context) {
        let before = self.pending.len();
        self.pending.retain(|job| job.visible);
        if self.pending.len() != before {
            ctx.request_repaint();
        }
    }

    fn image(&mut self, ctx: &Context, path: &std::path::Path, page: usize) -> Option<Tile> {
        if let Some(i) = self
            .cache
            .iter()
            // Both keys come from the same absolute batch path. Avoid parsing
            // Windows path components on every cache probe during scrolling.
            .position(|((p, j), ..)| *j == page && p.as_os_str() == path.as_os_str())
        {
            let hit = self.cache.remove(i).unwrap();
            self.cache.push_front(hit);
            return self.cache[0].2;
        }
        if let Some(job) = self
            .pending
            .iter_mut()
            .find(|job| job.key.1 == page && job.key.0.as_os_str() == path.as_os_str())
        {
            job.visible = true;
            return None;
        }
        if self.pending.len() >= MAX_PENDING {
            return None;
        }
        let key = (path.to_owned(), page);
        let (tx, rx) = mpsc::channel();
        let live = std::sync::Arc::new(());
        let job = (key.clone(), tx, std::sync::Arc::downgrade(&live));
        let lane = &mut self.workers[self.next];
        self.next ^= 1;
        if let Err(failed) = lane.get_or_insert_with(|| worker(ctx.clone())).send(job) {
            let fresh = worker(ctx.clone());
            let _ = fresh.send(failed.0);
            *lane = Some(fresh);
        }
        self.pending.push(Pending {
            key,
            result: rx,
            _live: live,
            visible: true,
        });
        None
    }

    pub fn draw(
        &mut self,
        ui: &Ui,
        r: Rect,
        file: &crate::batch::File,
        entry: &crate::TableRow,
        expanded: bool,
        color: Color32,
        viewer: &crate::viewer::Viewer,
        batch: &mut TileBatch,
    ) {
        let p = ui.painter();
        let j = entry.page;
        let name = if entry.child {
            file.design()
                .map_or_else(|| format!("Page {}", j + 1), |d| d.label(j))
        } else {
            file.name()
        };
        let caption = fitted_text(p, r.width() - 10., &name, FontId::proportional(13.), color);
        p.galley(
            pos2(r.center().x - caption.size().x / 2., r.bottom() - 22.),
            caption,
            color,
        );
        let mut area = r.shrink(8.);
        area.max.y = r.bottom() - 27.;
        let image = viewer
            .cached_texture(&file.path, j)
            .map(|texture| Tile {
                id: texture.id(),
                size: texture.size_vec2(),
                uv: Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            })
            .or_else(|| self.image(ui.ctx(), &file.path, j));
        if let Some(tile) = image {
            batch.add(tile, area);
        } else {
            let ext = file
                .path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_uppercase();
            let paper = Rect::from_center_size(area.center(), vec2(40., 48.));
            border(p, paper, 4, color);
            p.text(
                area.center(),
                Align2::CENTER_CENTER,
                ext,
                FontId::monospace(11.),
                color,
            );
        }
        if entry.group {
            let at = r.left_top() + vec2(13., 13.);
            batch.arrows.push(Shape::rect_filled(
                Rect::from_center_size(at, Vec2::splat(20.)),
                5,
                palette(ui.visuals().dark_mode).status[entry.state].fill,
            ));
            let d = if expanded { vec2(0., 1.) } else { vec2(1., 0.) };
            let a = vec2(-d.y, d.x);
            batch.arrows.push(Shape::line(
                vec![at - d * 2. - a * 4., at + d * 2., at - d * 2. + a * 4.],
                Stroke::new(1.5_f32, color),
            ));
        }
    }
}

// Drain a short batch without waiting for UI frames. Skip tiles scrolled out of view.
fn worker(ctx: Context) -> mpsc::Sender<Job> {
    let (tx, rx) = mpsc::channel::<Job>();
    std::thread::spawn(move || {
        #[cfg(windows)]
        let mut child = None;
        while let Ok(((path, page), reply, live)) = rx.recv_timeout(Duration::from_secs(8)) {
            if live.strong_count() == 0 {
                continue;
            }
            #[cfg(windows)]
            let image = read_tile(&mut child, &path, page);
            #[cfg(not(windows))]
            let image = None;
            if reply.send(image).is_ok() {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
        }
        #[cfg(windows)]
        if let Some(mut process) = child {
            drop(process.stdin.take());
            let _ = process.wait();
        }
    });
    tx
}

#[cfg(windows)]
fn read_tile(
    child: &mut Option<std::process::Child>,
    path: &std::path::Path,
    page: usize,
) -> Option<ColorImage> {
    use std::{
        io::Write,
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    if crate::raster::is_webp(path) {
        if let Some(image) = crate::raster::webp_scaled(path, 224.) {
            return Some(image);
        }
    }
    if child.is_none() {
        let exe = crate::tray::preview_program().ok()?;
        *child = Some(
            Command::new(&exe)
                .current_dir(exe.parent()?)
                .creation_flags(0x08000000 | 0x00004000) // No console, below normal priority
                .arg("--tiles")
                .arg(std::process::id().to_string())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .ok()?,
        );
    }
    let process = child.as_mut()?;
    if writeln!(process.stdin.as_mut()?, "{}\t{}", page, path.display()).is_ok() {
        if let Some(image) = crate::viewer::read_frame(process.stdout.as_mut()?) {
            return Some(image);
        }
    }
    drop(process.stdin.take());
    let _ = process.wait();
    *child = None;
    None
}

#[test]
fn batches_visible_tiles_and_cancels_stale_work() {
    let ctx = Context::default();
    let (tx, rx) = mpsc::channel();
    let mut thumbs = Thumbs {
        workers: [Some(tx.clone()), Some(tx)],
        ..Default::default()
    };
    let path = std::path::Path::new("book.pdf");
    for page in 0..24 {
        assert!(thumbs.image(&ctx, path, page).is_none());
    }
    thumbs.image(&ctx, path, 0);
    thumbs.finish_frame(&ctx);
    let jobs: Vec<_> = rx.try_iter().collect();
    assert_eq!(jobs.len(), MAX_PENDING);
    for (_, reply, _) in &jobs[..3] {
        reply
            .send(Some(ColorImage::new([2, 2], Color32::WHITE)))
            .unwrap();
    }
    thumbs.poll(&ctx);
    assert_eq!(thumbs.cache.len(), UPLOADS_PER_FRAME);
    thumbs.image(&ctx, path, 2);
    thumbs.image(&ctx, path, 3);
    thumbs.finish_frame(&ctx);
    assert_eq!(thumbs.pending.len(), 2);
    assert_eq!(jobs[4].2.strong_count(), 0);
    thumbs.poll(&ctx);
    thumbs.finish_frame(&ctx);
    assert!(thumbs.pending.is_empty());
    for page in 0..3 {
        assert!(thumbs.image(&ctx, path, page).is_some());
    }
    assert!(rx.try_recv().is_err());
}

#[test]
fn ready_grid_groups_visible_images_by_texture() {
    let ctx = Context::default();
    let mut sheets = Vec::new();
    let mut batch = TileBatch::default();
    let mut regions = Vec::new();
    for i in 0..42 {
        let tile = upload(
            &ctx,
            &mut sheets,
            i,
            ColorImage::new([224, 143], Color32::WHITE),
        )
        .unwrap();
        assert!(tile.uv.min.x >= 0. && tile.uv.max.y <= 1.);
        assert!(
            !regions
                .iter()
                .any(|&(id, area)| id == tile.id && tile.uv.intersects(area))
        );
        regions.push((tile.id, tile.uv));
        batch.add(tile, rect(0., 0., 80., 68.));
    }
    assert_eq!(batch.meshes.len(), 3);
    assert_eq!(
        batch.meshes.iter().map(|m| m.vertices.len()).sum::<usize>(),
        42 * 4
    );
    let replacement = upload(
        &ctx,
        &mut sheets,
        0,
        ColorImage::new([143, 224], Color32::WHITE),
    )
    .unwrap();
    assert_eq!(replacement.id, regions[0].0);
    assert_eq!(replacement.uv.min, regions[0].1.min);
}
