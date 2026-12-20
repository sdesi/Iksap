use crate::{psd, theme::*};
use eframe::egui::*;
use std::{
    fs::File,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdout, Stdio},
};

pub const IMAGES: &[&str] = &[
    "jpg", "jpeg", "jfif", "jpe", "png", "bmp", "gif", "tif", "tiff", "webp", "ico", "psd", "psb",
    "avif", "heic", "heif", "jxl", "wdp", "jxr",
];
const PAPER: [(&str, u32, u32); 5] = [
    ("A6", 105, 148),
    ("A5", 148, 210),
    ("A4", 210, 297),
    ("A3", 297, 420),
    ("A2", 420, 594),
];

pub struct Raster {
    pub pixels: [u32; 2],
    pub cmyk: bool,
    layers: Option<u16>,
    tiff: bool,
    pub psd: Option<psd::Document>,
}

impl Raster {
    pub fn size(&self) -> String {
        let [w, h] = self.pixels;
        format!("{w}×{h} px")
    }

    // Scale uniformly until the whole sheet is covered, cropping excess on one axis.
    fn ppi(&self) -> [u32; 5] {
        let [w, h] = self.pixels;
        PAPER.map(|(_, short, long)| {
            let density = (w.min(h) as f64 / short as f64).min(w.max(h) as f64 / long as f64);
            (25.4 * density).round() as u32
        })
    }

    pub fn badge(&self, limit: u32) -> String {
        if let Some(doc) = &self.psd {
            return if self.low_ppi(limit) {
                "Low PPI".into()
            } else if doc.partial {
                "Partial data".into()
            } else {
                doc.ppi.map_or_else(
                    || "PPI unknown".into(),
                    |dpi| format!("{} PPI", psd::density(dpi)),
                )
            };
        }
        let n = self.ppi().partition_point(|&v| v >= limit);
        if n == 0 {
            "Low PPI".into()
        } else {
            format!("Up to {}", PAPER[n - 1].0)
        }
    }

    pub fn state(&self, limit: u32) -> usize {
        if self.psd.is_some() {
            return if self.low_ppi(limit) { 2 } else { 0 };
        }
        let values = self.ppi();
        if values[0] < limit {
            2
        } else if values[4] >= limit {
            1
        } else {
            0
        }
    }

    fn low_ppi(&self, limit: u32) -> bool {
        self.psd.as_ref().is_some_and(|doc| {
            doc.ppi
                .into_iter()
                .chain(
                    doc.layers
                        .iter()
                        .filter(|l| !l.hidden)
                        .filter_map(|l| l.ppi),
                )
                .any(|v| v.into_iter().any(|d| d.round() < limit as f64))
        })
    }

    pub fn panel_height(&self) -> f32 {
        if let Some(doc) = &self.psd {
            47. + 19. * doc.layers.len().min(4) as f32
        } else if self.tiff {
            45.
        } else {
            25.
        }
    }

    fn layer_label(&self) -> String {
        self.layers
            .map_or_else(|| "Layers unavailable".into(), |n| format!("Layers  {n}"))
    }

    pub fn summary(&self, limit: u32) -> String {
        if let Some(doc) = &self.psd {
            return format!(
                "{} · {} · {} layers",
                self.size(),
                self.badge(limit),
                doc.layers.len()
            );
        }
        let mut line = format!("{} · {} at {} PPI", self.size(), self.badge(limit), limit);
        if self.tiff {
            line.push_str(&format!(" · {}", self.layer_label()));
        }
        line
    }

    pub fn panel(&self, ui: &mut Ui, area: Rect, limit: u32, path: &Path) {
        let colors = palette(ui.visuals().dark_mode);
        let p = ui.painter_at(area);
        let y = area.top() + 9.;
        if let Some(doc) = &self.psd {
            let dpi = doc.ppi.map_or_else(
                || "PPI unknown".into(),
                |v| format!("{} PPI", psd::density(v)),
            );
            let unit = if doc.layers.len() == 1 {
                "layer"
            } else {
                "layers"
            };
            let partial = if doc.partial { " · Partial" } else { "" };
            text(
                &p,
                area.left(),
                y,
                &format!(
                    "Document  {dpi}     ·     {} {unit}{partial}",
                    doc.layers.len()
                ),
                13.,
                colors.ink,
            );
            p.text(
                pos2(area.right(), y),
                Align2::RIGHT_CENTER,
                format!("Min. {limit} PPI"),
                FontId::proportional(12.),
                colors.muted,
            );
            let list = rect(
                area.left(),
                area.top() + 20.,
                area.width(),
                area.height() - 47.,
            );
            if !doc.layers.is_empty() {
                ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
                    ui.set_clip_rect(list);
                    ui.spacing_mut().item_spacing.y = 0.;
                    ScrollArea::vertical()
                        .id_salt(("psd-layers", path))
                        .scroll_bar_visibility(if doc.layers.len() > 4 {
                            scroll_area::ScrollBarVisibility::AlwaysVisible
                        } else {
                            scroll_area::ScrollBarVisibility::AlwaysHidden
                        })
                        .show_rows(ui, 19., doc.layers.len(), |ui, range| {
                            for i in range {
                                let layer = &doc.layers[i];
                                let (r, _) = ui.allocate_exact_size(
                                    vec2(ui.available_width() - 10., 19.),
                                    Sense::hover(),
                                );
                                let x = r.left() + layer.depth.min(8) as f32 * 11.;
                                let y = r.center().y;
                                let kind = if layer.hidden {
                                    format!("{} · Hidden", layer.kind)
                                } else {
                                    layer.kind.into()
                                };
                                let label = if layer.depth > 0 {
                                    format!("↳ {}", layer.name)
                                } else {
                                    layer.name.clone()
                                };
                                let low = layer.ppi.is_some_and(|v| {
                                    v.into_iter().any(|d| d.round() < limit as f64)
                                });
                                let value = match layer.ppi {
                                    Some(v) => format!("{} PPI", psd::density(v)),
                                    None if matches!(layer.kind, "Pixels" | "Smart" | "PSD") => {
                                        "Unknown".into()
                                    }
                                    None => String::new(),
                                };
                                let font = FontId::monospace(12.);
                                let g = ui.painter().layout_no_wrap(
                                    value,
                                    font,
                                    if low { colors.warning.text } else { colors.ink },
                                );
                                let ink = if layer.hidden {
                                    colors.muted
                                } else {
                                    colors.ink
                                };
                                let available = r.right() - x - g.size().x - 25.;
                                let kind = fitted_text(
                                    ui.painter(),
                                    (available * 0.45).min(135.),
                                    &kind,
                                    FontId::proportional(12.),
                                    colors.muted,
                                );
                                let title = fitted_text(
                                    ui.painter(),
                                    available - kind.size().x,
                                    &label,
                                    FontId::proportional(12.),
                                    ink,
                                );
                                let at = pos2(x + title.size().x + 10., y - g.size().y * 0.5);
                                ui.painter()
                                    .galley(pos2(x, y - title.size().y * 0.5), title, ink);
                                ui.painter().galley(
                                    pos2(at.x + g.size().x + 10., y - kind.size().y * 0.5),
                                    kind,
                                    colors.muted,
                                );
                                if low {
                                    colors.warning.badge(
                                        ui.painter(),
                                        rect(at.x - 4., y - 8., g.size().x + 8., 16.),
                                        4,
                                        0.5,
                                    )
                                }
                                ui.painter().galley(at, g, colors.ink);
                            }
                        });
                });
            }
        }
        if self.tiff {
            text(
                &p,
                area.left(),
                y,
                &format!("Min. {limit} PPI"),
                12.,
                colors.muted,
            );
            p.text(
                pos2(area.right(), y),
                Align2::RIGHT_CENTER,
                self.layer_label(),
                FontId::proportional(13.),
                colors.ink,
            );
        }
        let y = area.bottom() - 12.;
        text(&p, area.left(), y, "PPI", 12., colors.muted);
        let step = (area.width() - 26. + 4.) / 5.;
        for (i, ((name, _, _), ppi)) in PAPER.into_iter().zip(self.ppi()).enumerate() {
            let tone = colors.status[if ppi >= limit { 1 } else { 2 }];
            let tile = rect(area.left() + 26. + i as f32 * step, y - 11., step - 4., 22.);
            tone.badge(&p, tile, 5, 0.48);
            let value = if ppi == 0 {
                "<1".into()
            } else {
                ppi.to_string()
            };
            p.text(
                tile.center(),
                Align2::CENTER_CENTER,
                format!("{name}  {value}"),
                FontId::monospace(if value.len() > 4 { 10. } else { 12. }),
                tone.text,
            );
        }
    }
}

// Reuse a single Windows decoder process across each batch, reading only headers.
#[derive(Default)]
pub struct Reader(Option<(Child, BufReader<ChildStdout>)>);

impl Reader {
    pub fn inspect(&mut self, path: &Path) -> Result<Raster, String> {
        if is_webp(path) {
            let decoder = webp(path).ok_or("Could not read WebP")?;
            let (w, h) = decoder.dimensions();
            return Ok(Raster {
                pixels: [w, h],
                cmyk: false,
                layers: None,
                tiff: false,
                psd: None,
            });
        }
        let mut line = String::new();
        if !matches!(self.read(path, &mut line), Ok(1..)) {
            self.0 = None;
            return Err("Image reader unavailable".into());
        }
        let mut fields = line.trim_end().split('\t');
        let mut dimension = || {
            fields
                .next()
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|&n| n > 0)
        };
        let (Some(w), Some(h)) = (dimension(), dimension()) else {
            return Err("Unreadable image or missing Windows codec".into());
        };
        let cmyk = fields.next() == Some("CMYK");
        let layers = fields.next().and_then(|value| value.parse().ok());
        let tiff = path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("tif") || s.eq_ignore_ascii_case("tiff"));
        Ok(Raster {
            pixels: [w, h],
            cmyk,
            layers,
            tiff,
            psd: path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("psd") || s.eq_ignore_ascii_case("psb"))
                .then(|| psd::inspect(path)),
        })
    }

    fn read(&mut self, path: &Path, line: &mut String) -> std::io::Result<usize> {
        if let Some((child, _)) = &mut self.0 {
            writeln!(child.stdin.as_mut().unwrap(), "{}", path.display())?;
        } else {
            let mut child = crate::design::helper(path, "--raster-info")?
                .stdin(Stdio::piped())
                .spawn()?;
            let out = BufReader::new(child.stdout.take().unwrap());
            self.0 = Some((child, out));
        }
        self.0.as_mut().unwrap().1.read_line(line)
    }
}

pub fn is_webp(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("webp"))
}

fn webp(path: &Path) -> Option<image_webp::WebPDecoder<BufReader<File>>> {
    let input = BufReader::new(File::open(path).ok()?);
    image_webp::WebPDecoder::new(input).ok()
}

pub fn smart_object(path: &Path) -> Result<std::path::PathBuf, String> {
    let mut output = path.with_extension("psd");
    for i in 2.. {
        if !output.try_exists().map_err(|e| e.to_string())? {
            break;
        }
        let mut stem = path.file_stem().unwrap_or_default().to_owned();
        stem.push(format!("_{i:02}.psd"));
        output = path.with_file_name(stem);
    }
    let mut cmd = crate::design::helper(path, "--smart").map_err(|e| e.to_string())?;
    cmd.arg(&output);
    // WebP is decoded here at full resolution even if Windows lacks its codec.
    let payload = if is_webp(path) {
        let mut decoder = webp(path).ok_or("Could not read WebP")?;
        let (w, h) = decoder.dimensions();
        let size = decoder
            .output_buffer_size()
            .filter(|n| *n <= 512 << 20)
            .ok_or("WebP too large")?;
        decoder.set_memory_limit(512 << 20);
        let mut bytes = vec![0; size];
        decoder.read_image(&mut bytes).map_err(|e| e.to_string())?;
        cmd.arg(w.to_string())
            .arg(h.to_string())
            .arg(if decoder.has_alpha() { "4" } else { "3" });
        Some(bytes)
    } else {
        None
    };
    let mut child = cmd
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(data) = payload {
        let _ = child.stdin.take().unwrap().write_all(&data);
    }
    let result = child.wait_with_output().map_err(|e| e.to_string())?;
    if !result.status.success() {
        return Err(format!(
            "PSD export failed · {}",
            String::from_utf8_lossy(&result.stdout).trim()
        ));
    }
    Ok(output)
}

pub fn webp_preview(path: &Path) -> Option<ColorImage> {
    webp_scaled(path, 2400.)
}

pub fn webp_scaled(path: &Path, max_edge: f64) -> Option<ColorImage> {
    let mut decoder = webp(path)?;
    let (w, h) = decoder.dimensions();
    let bytes = decoder.output_buffer_size()?;
    if bytes > 128 << 20 {
        return None;
    }
    decoder.set_memory_limit(128 << 20);
    let mut data = vec![0; bytes];
    decoder.read_image(&mut data).ok()?;
    let scale = (max_edge / w.max(h) as f64).min(1.);
    let [width, height] = [w, h].map(|n| (n as f64 * scale).round().max(1.) as usize);
    let channels = if decoder.has_alpha() { 4 } else { 3 };
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let index = (y * h as usize / height * w as usize + x * w as usize / width) * channels;
            let pixel = &data[index..index + channels];
            pixels.push(Color32::from_rgba_unmultiplied(
                pixel[0],
                pixel[1],
                pixel[2],
                pixel.get(3).copied().unwrap_or(255),
            ));
        }
    }
    Some(ColorImage {
        size: [width, height],
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batch::{Document, File as Entry};

    #[test]
    fn fill_sheet_ppi_is_independent_of_orientation_and_threshold() {
        let mut image = Raster {
            pixels: [2480, 3508],
            cmyk: false,
            layers: Some(3),
            tiff: true,
            psd: None,
        };
        assert_eq!(image.ppi(), [600, 424, 300, 212, 150]);
        assert_eq!(image.badge(300), "Up to A4");
        assert_eq!(image.badge(301), "Up to A5");
        assert_eq!(image.state(150), 1);
        assert_eq!(image.state(601), 2);
        image.pixels.reverse();
        assert_eq!(image.ppi(), [600, 424, 300, 212, 150]);
        image.pixels = [3000, 1500];
        assert_eq!(image.ppi()[2], 181);
        let file = Entry {
            path: "image.tiff".into(),
            scan: Some(Ok(Document::Raster(image))),
        };
        let row = file.rows().next().unwrap();
        assert_eq!(row, ["", "3000×1500 px", "", "", "", ""]);
    }

    #[test]
    fn webp_without_windows_codec() {
        let path = std::env::temp_dir().join(format!("iksap-{}.WeBp", std::process::id()));
        std::fs::write(
            &path,
            [
                82, 73, 70, 70, 34, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 32, 22, 0, 0, 0, 48, 1, 0,
                157, 1, 42, 1, 0, 1, 0, 14, 192, 254, 37, 164, 0, 3, 112, 0, 0, 0, 0,
            ],
        )
        .unwrap();
        let image = Reader::default().inspect(&path);
        let preview = webp_preview(&path);
        std::fs::remove_file(path).unwrap();
        assert_eq!(image.unwrap().pixels, [1, 1]);
        assert_eq!(preview.unwrap().size, [1, 1]);
    }
}
