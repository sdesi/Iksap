use crate::review::Highlight;
use crate::{theme::*, viewer::PageRef};
use eframe::egui::*;
use std::{io::Read, sync::mpsc};

struct Plane {
    width: usize,
    height: usize,
    bytes: Vec<u8>,
}

impl Plane {
    fn read(input: &mut impl Read, channels: usize, limit: usize) -> Option<Self> {
        let mut header = [0; 8];
        input.read_exact(&mut header).ok()?;
        let width = u32::from_le_bytes(header[..4].try_into().ok()?) as usize;
        let height = u32::from_le_bytes(header[4..].try_into().ok()?) as usize;
        if !(1..=limit).contains(&width) || !(1..=limit).contains(&height) {
            return None;
        }
        let mut bytes = vec![0; width * height * channels];
        input.read_exact(&mut bytes).ok()?;
        Some(Self {
            width,
            height,
            bytes,
        })
    }
    fn pixel(&self, uv: Pos2) -> usize {
        index(uv, self.width, self.height)
    }
}

fn index(uv: Pos2, w: usize, h: usize) -> usize {
    let x = ((uv.x * w as f32) as usize).min(w - 1);
    let y = ((uv.y * h as f32) as usize).min(h - 1);
    y * w + x
}

struct Inks {
    cmyk: Plane,
    spots: Vec<(String, Vec<u8>)>,
    rgb: Option<Plane>,
}

impl Inks {
    fn read(mut input: impl Read) -> Option<Self> {
        let cmyk = Plane::read(&mut input, 4, 3001)?;
        let mut flag = [0];
        input.read_exact(&mut flag).ok()?;
        let mut map = Self {
            cmyk,
            spots: Vec::new(),
            rgb: None,
        };
        let count = flag[0] as usize;
        let pixels = map.cmyk.width * map.cmyk.height;
        if count > 60 || pixels * (4 + count) > 80 * 1024 * 1024 {
            return None;
        }
        for _ in 0..count {
            input.read_exact(&mut flag).ok()?;
            let mut name = vec![0; flag[0] as usize];
            input.read_exact(&mut name).ok()?;
            let name = String::from_utf8_lossy(&name).replace(char::is_control, " ");
            let mut plate = vec![0; pixels];
            input.read_exact(&mut plate).ok()?;
            map.spots.push((name, plate));
        }
        input.read_exact(&mut flag).ok()?;
        if flag[0] == 1 {
            map.rgb = Some(Plane::read(&mut input, 1, 2401)?);
        }
        Some(map)
    }

    fn sample(&self, uv: Pos2) -> Option<[u16; 4]> {
        if self
            .rgb
            .as_ref()
            .is_some_and(|mask| mask.bytes[mask.pixel(uv)] == 255)
        {
            return None;
        }
        Some(self.process(uv))
    }

    fn process(&self, uv: Pos2) -> [u16; 4] {
        let i = self.cmyk.pixel(uv) * 4;
        std::array::from_fn(|ch| (self.cmyk.bytes[i + ch] as u16 * 100 + 127) / 255)
    }

    fn active_spots(&self, uv: Pos2) -> Vec<String> {
        let at = self.cmyk.pixel(uv);
        self.spots
            .iter()
            .filter(|(_, plate)| plate[at] != 0)
            .map(|(name, plate)| {
                let percent = (plate[at] as u16 * 100 + 127) / 255;
                if percent == 0 {
                    format!("{name} <1%")
                } else {
                    format!("{name}  {percent}%")
                }
            })
            .collect()
    }
}

fn estimate(rgb: [u8; 3]) -> [u16; 4] {
    let peak = *rgb.iter().max().unwrap() as u16;
    let [c, m, y] = rgb.map(|v| ((peak - v as u16) * 100 + peak / 2) / peak.max(1));
    [c, m, y, ((255 - peak) * 100 + 127) / 255]
}

#[derive(Default)]
pub struct Meter {
    map: Option<Inks>,
    overlays: Vec<(Highlight, Option<TextureHandle>)>,
    pending: Option<(Highlight, mpsc::Receiver<Option<ColorImage>>)>,
    overlay_cancel: Option<mpsc::Receiver<std::process::ChildStdin>>,
    hover: Option<(Highlight, f64)>,
    result: Option<mpsc::Receiver<Inks>>,
    // The pipe in this queue stays open only for the current page.
    _cancel: Option<mpsc::Receiver<std::process::ChildStdin>>,
}

impl Meter {
    // The meter is reset whenever the file, page or layer visibility changes.
    pub fn overlay(
        &mut self,
        ctx: &Context,
        page: PageRef<'_>,
        sheet: &iksap::Page,
        query: Option<Highlight>,
    ) -> Option<TextureId> {
        if let Some((key, rx)) = &self.pending {
            if let Ok(result) = rx.try_recv() {
                if self.overlays.len() == 3 {
                    self.overlays.remove(0);
                }
                self.overlays.push((
                    *key,
                    result.map(|pixels| {
                        ctx.load_texture("preflight", pixels, TextureOptions::LINEAR)
                    }),
                ));
                self.pending = None;
                self.overlay_cancel = None;
            } else if Some(*key) != query {
                self.pending = None;
                self.overlay_cancel = None;
            }
        }
        let Some(key) = query else {
            self.hover = None;
            return None;
        };
        let Highlight::Objects(kind, value) = key else {
            return None;
        };
        if let Some((_, image)) = self.overlays.iter().find(|(k, _)| *k == key) {
            return image.as_ref().map(TextureHandle::id);
        }
        if self.pending.is_some() {
            return None;
        }
        let now = ctx.input(|i| i.time);
        if !self.hover.is_some_and(|(k, _)| k == key) {
            self.hover = Some((key, now));
        }
        let delay = 0.075 - (now - self.hover?.1);
        if delay > 0. {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(delay + 0.017));
            return None;
        }
        let fonts = if kind == "fonts" {
            sheet
                .artwork
                .as_ref()
                .ok()?
                .checks
                .missing_fonts
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            String::new()
        };
        let (tx, rx) = mpsc::channel();
        let (keep, cancel) = mpsc::channel();
        self.overlay_cancel = Some(cancel);
        self.pending = Some((key, rx));
        let (file, index, bits) = (page.0.to_owned(), page.1, page.2.unwrap_or("").to_owned());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = crate::design::helper(&file, "--highlight")
                .ok()
                .and_then(|mut cmd| {
                    let mut child = cmd
                        .arg(index.to_string())
                        .arg(bits)
                        .arg(kind)
                        .arg(value.to_string())
                        .arg(fonts)
                        .stdin(std::process::Stdio::piped())
                        .spawn()
                        .ok()?;
                    let _ = keep.send(child.stdin.take()?);
                    let image = crate::viewer::read_frame(child.stdout.take()?);
                    child.wait().ok()?.success().then_some(image).flatten()
                });
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        None
    }

    // The ink planes are only useful when the pointer is over the actual page.
    pub fn sample_page(&mut self, ctx: &Context, page: PageRef<'_>, spots: bool) {
        if self._cancel.is_some() {
            return;
        }
        #[cfg(windows)]
        {
            use std::{
                os::windows::process::CommandExt,
                process::{Command, Stdio},
            };
            let (send, result) = mpsc::channel();
            let (keep, cancel) = mpsc::channel();
            self.result = Some(result);
            self._cancel = Some(cancel);
            let ctx = ctx.clone();
            let file = page.0.to_owned();
            let index = page.1;
            let bits = page.2.unwrap_or("").to_owned();
            std::thread::spawn(move || {
                let Ok(exe) = crate::tray::preview_program() else {
                    return;
                };
                let Ok(mut child) = Command::new(&exe)
                    .current_dir(exe.parent().unwrap())
                    .creation_flags(0x08000000)
                    .arg(if spots { "--spots" } else { "--inks" })
                    .arg(index.to_string())
                    .arg(bits)
                    .arg(file)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .spawn()
                else {
                    return;
                };
                let _ = keep.send(child.stdin.take().unwrap());
                let map = Inks::read(child.stdout.take().unwrap());
                if child.wait().is_ok_and(|s| s.success())
                    && let Some(map) = map
                {
                    let _ = send.send(map);
                    ctx.request_repaint();
                }
            });
        }
    }

    pub fn update(&mut self) {
        let Some(rx) = &self.result else { return };
        match rx.try_recv() {
            Ok(map) => self.map = Some(map),
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => {}
        }
        self.result = None;
        self._cancel = None;
    }

    pub fn draw(&self, ui: &Ui, area: Rect, sample: Option<(Pos2, &ColorImage)>, cmyk: bool) {
        let colors = palette(ui.visuals().dark_mode);
        let y = area.center().y;
        let x = area.left();
        let p = ui.painter_at(area);
        let chip = rect(x, y - 8., 16., 16.);
        let rgb = sample.map(|(uv, image)| {
            let px = image.pixels[index(uv, image.width(), image.height())];
            let white = 255 - px.a();
            let rgb = [px.r(), px.g(), px.b()].map(|v| v.saturating_add(white));
            p.rect_filled(chip, 3, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
            rgb
        });
        border(&p, chip, 3, colors.line);
        if let (Some((uv, _)), Some(map)) = (sample, &self.map) {
            let mut spots = map.active_spots(uv);
            if !spots.is_empty() {
                let [c, m, yellow, k] = map.process(uv);
                if [c, m, yellow, k] != [0; 4] {
                    spots.push(format!("C {c}%  M {m}%  Y {yellow}%  K {k}%"));
                }
                text(&p, x + 24., y, "SPOT", 13., colors.muted);
                let layout = p.layout(
                    spots.join("   ·   "),
                    FontId::monospace(13.),
                    colors.ink,
                    area.width() - 82.,
                );
                let at = pos2(x + 82., y + 8. - layout.size().y);
                if layout.size().y > 22. {
                    ui.painter().rect_filled(
                        Rect::from_min_size(at, layout.size()).expand(4.),
                        4,
                        colors.grey,
                    );
                }
                ui.painter().galley(at, layout, colors.ink);
                return;
            }
        }
        let mapped = sample.and_then(|(uv, _)| self.map.as_ref()?.sample(uv));
        let use_inks = mapped.is_some() || (cmyk && (self.map.is_none() || sample.is_none()));
        let estimated = use_inks && self.map.is_none() && rgb.is_some();
        let label = if estimated {
            "≈ CMYK"
        } else if use_inks {
            "CMYK"
        } else {
            "RGB"
        };
        text(&p, x + 24., y, label, 13., colors.muted);
        let step = (area.width() - 169.) / if use_inks { 4. } else { 3. };
        let numbers = |x: f32, s: String| {
            p.text(
                pos2(x, y),
                Align2::LEFT_CENTER,
                s,
                FontId::monospace(13.),
                colors.ink,
            );
        };
        let paint = |i: usize, tint: Color32, s: String| {
            let x = x + 82. + step * i as f32;
            p.rect_filled(rect(x, y - 6., 3., 12.), 1, tint);
            numbers(x + 8., s);
        };
        let col = Color32::from_rgb;
        let summary = if use_inks {
            let ink = mapped.or_else(|| rgb.map(estimate));
            let accents = [
                col(0, 157, 209),
                col(215, 51, 121),
                col(218, 175, 15),
                colors.ink,
            ];
            for (i, c) in "CMYK".chars().enumerate() {
                paint(
                    i,
                    accents[i],
                    ink.map_or_else(|| format!("{c} —"), |a| format!("{c} {:3}%", a[i])),
                );
            }
            ink.map_or_else(
                || "Total —".into(),
                |a| format!("Total {}%", a.iter().sum::<u16>()),
            )
        } else {
            // RGB channel markers represent ink values independently of the preflight palette.
            let accents = if ui.visuals().dark_mode {
                [col(255, 118, 144), col(89, 211, 167), col(72, 134, 212)]
            } else {
                [col(204, 45, 75), col(0, 148, 106), col(72, 134, 212)]
            };
            for (i, c) in "RGB".chars().enumerate() {
                paint(
                    i,
                    accents[i],
                    rgb.map_or_else(|| format!("{c} —"), |a| format!("{c} {:3}", a[i])),
                );
            }
            rgb.map_or_else(
                || "HEX —".into(),
                |[r, g, b]| format!("HEX #{r:02X}{g:02X}{b:02X}"),
            )
        };
        p.text(
            pos2(area.right(), y),
            Align2::RIGHT_CENTER,
            summary,
            FontId::monospace(13.),
            colors.ink,
        );
    }
}

#[test]
fn ink_estimates_and_mixed_page() {
    assert_eq!(estimate([0; 3]), [0, 0, 0, 100]);
    assert_eq!(estimate([255; 3]), [0; 4]);
    assert_eq!(estimate([0, 255, 255]), [100, 0, 0, 0]);
    let input = [
        2, 0, 0, 0, 1, 0, 0, 0, 153, 102, 102, 255, 0, 0, 0, 0, 0, 1, 2, 0, 0, 0, 1, 0, 0, 0, 0,
        255, 0,
    ];
    let map = Inks::read(input.as_slice()).unwrap();
    assert_eq!(map.sample(pos2(0., 0.)), Some([60, 40, 40, 100]));
    assert_eq!(map.sample(pos2(1., 1.)), None);
    assert!(Inks::read(&input[..15]).is_none());
}

#[test]
fn spot_tints_are_independent_of_process_and_rgb() {
    let mut input = vec![2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 255, 0, 0, 0, 0, 2];
    input.extend_from_slice(b"\x0dPANTONE 186 C\xb2\0\x07Varnish\xff\0\0");
    let map = Inks::read(input.as_slice()).unwrap();
    assert_eq!(
        map.active_spots(Pos2::ZERO),
        ["PANTONE 186 C  70%", "Varnish  100%"]
    );
    assert_eq!(map.process(Pos2::ZERO), [0, 0, 0, 100]);
    assert!(map.active_spots(pos2(1., 1.)).is_empty());
    assert!(Inks::read(&input[..input.len() - 2]).is_none());
}
