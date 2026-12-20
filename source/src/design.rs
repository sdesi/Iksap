use crate::theme::*;
use eframe::egui::*;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

pub struct Board {
    pub name: String,
    pub size: Option<[f64; 2]>,
}

pub struct Design {
    pub boards: Vec<Board>,
    pub mode: String,
    pub profile: String,
    pub notice: String,
    pub source: String,
    pub layout: bool,
    pub can_switch: bool,
    pub related: bool,
    layers: Vec<String>,
    initial: String,
    pub bits: String,
}

pub(crate) fn helper(path: &Path, mode: &str) -> std::io::Result<Command> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let program = crate::tray::preview_program()?;
        let mut cmd = Command::new(&program);
        cmd.current_dir(program.parent().unwrap())
            .creation_flags(0x08000000)
            .arg(mode)
            .arg(std::process::id().to_string())
            .arg(path)
            .stdout(Stdio::piped());
        Ok(cmd)
    }
    #[cfg(not(windows))]
    {
        let _ = (path, mode);
        Err(std::io::Error::other("Preview requires Windows"))
    }
}

impl Design {
    pub fn inspect(path: &Path, alternate: bool) -> Result<Self, String> {
        let output = helper(
            path,
            if alternate {
                "--design-info-alt"
            } else {
                "--design-info"
            },
        )
        .and_then(|mut cmd| cmd.output())
        .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err("Could not read document".into());
        }
        let layout = path.extension().is_some_and(|ext| {
            ext.eq_ignore_ascii_case("indd") || ext.eq_ignore_ascii_case("indt")
        });
        let mut doc = Self::parse(&String::from_utf8_lossy(&output.stdout), layout)?;
        if layout && doc.profile.is_empty() && doc.source == "Native" {
            doc.profile = layout_profiles(path);
        }
        Ok(doc)
    }

    fn parse(data: &str, layout: bool) -> Result<Self, String> {
        let mut lines = data.lines();
        let header = lines.next().unwrap_or("").split('\t').collect::<Vec<_>>();
        if let ["Error", error] = header[..] {
            return Err(error.into());
        }
        let ["Document", source, mode, profile, notice] = header[..] else {
            return Err("Missing preview data".into());
        };
        let mut doc = Self {
            boards: vec![],
            layers: vec![],
            initial: String::new(),
            bits: String::new(),
            source: source.into(),
            mode: mode.into(),
            profile: profile.into(),
            notice: notice.into(),
            layout,
            can_switch: false,
            related: false,
        };
        for line in lines {
            match line.split('\t').collect::<Vec<_>>()[..] {
                ["Alternate"] => doc.can_switch = true,
                ["Related"] => doc.related = true,
                ["Page", w, h, name] if doc.boards.len() < 100000 => {
                    let size = w
                        .parse::<f64>()
                        .ok()
                        .zip(h.parse::<f64>().ok())
                        .map(|(w, h)| [w, h])
                        .filter(|v| v.iter().all(|n| n.is_finite() && *n > 0.));
                    doc.boards.push(Board {
                        size,
                        name: name.into(),
                    });
                }
                ["Layer", bit @ ("0" | "1"), name] if doc.layers.len() < 30000 => {
                    doc.layers.push(name.into());
                    doc.initial.push_str(bit);
                }
                ["End"] if !doc.boards.is_empty() => {
                    doc.bits.clone_from(&doc.initial);
                    return Ok(doc);
                }
                _ => break,
            }
        }
        Err("Incomplete preview data".into())
    }

    pub fn label(&self, index: usize) -> String {
        let kind = if self.layout { "Page" } else { "Artboard" };
        format!("{kind} {}", index + 1)
    }

    pub fn row(&self, index: usize) -> [String; 6] {
        let size = self.boards[index]
            .size
            .map(|v| {
                let ([w, h], unit) = crate::page_dimensions(v);
                format!("{w}×{h} {unit}")
            })
            .unwrap_or_default();
        let profile = if self.profile.is_empty() {
            &self.mode
        } else {
            &self.profile
        };
        [
            (index + 1).to_string(),
            size,
            String::new(),
            profile.clone(),
            String::new(),
            String::new(),
        ]
    }

    pub fn panel(&mut self, ui: &mut Ui, area: Rect, path: &Path, index: usize) {
        let colors = palette(ui.visuals().dark_mode);
        let x = area.left();
        let y = area.top();
        let width = area.width() * 0.5;
        let p = ui.painter_at(area);
        let name = &self.boards[index].name;
        let mut title = self.label(index);
        if !name.is_empty() && name != &(index + 1).to_string() && name != &title {
            title.push_str(" · ");
            title.push_str(name);
        }
        fit(
            &p,
            x,
            y + 10.,
            width - 14.,
            &title,
            FontId::proportional(13.),
            colors.ink,
        );
        let info = rect(x, y + 21., width - 14., area.height() - 21.);
        ui.scope_builder(UiBuilder::new().max_rect(info), |ui| {
            ui.set_clip_rect(info);
            ScrollArea::vertical()
                .id_salt(("document", path))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    let pages = self.boards.len().to_string();
                    let visible = self.bits.bytes().filter(|v| *v == b'1').count();
                    let layers = format!("{} of {}", visible, self.layers.len());
                    let fields = [
                        (
                            if self.layout { "Pages" } else { "Artboards" },
                            pages.as_str(),
                        ),
                        ("Color mode", self.mode.as_str()),
                        ("ICC profile", self.profile.as_str()),
                        ("Preview", self.source.as_str()),
                        (
                            "Visible layers",
                            if self.layers.is_empty() {
                                ""
                            } else {
                                layers.as_str()
                            },
                        ),
                    ];
                    for (label, value) in fields {
                        if value.is_empty() && label != "ICC profile" {
                            continue;
                        }
                        let value = if value.is_empty() {
                            "Unavailable"
                        } else {
                            value
                        };
                        let (bounds, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 19.), Sense::hover());
                        let label_rect = ui.painter().text(
                            bounds.left_center(),
                            Align2::LEFT_CENTER,
                            label,
                            FontId::proportional(12.),
                            colors.muted,
                        );
                        let x = label_rect.right() + 8.;
                        let g = fitted_text(
                            ui.painter(),
                            bounds.right() - x,
                            value,
                            FontId::monospace(12.),
                            colors.ink,
                        );
                        ui.painter().galley(
                            pos2(x, bounds.center().y - g.size().y * 0.5),
                            g,
                            colors.ink,
                        );
                    }
                    if !self.notice.is_empty() {
                        ui.colored_label(colors.status[2].text, &self.notice);
                    }
                });
        });
        let x = x + width;
        text(&p, x, y + 10., "Layers", 13., colors.ink);
        if self.layers.is_empty() {
            text(&p, x, y + 31., "Unavailable", 12., colors.muted);
            return;
        }
        if self.bits != self.initial
            && ui
                .put(
                    rect(area.right() - 55., y, 55., 22.),
                    Button::new("Reset").frame(false),
                )
                .clicked()
        {
            self.bits.clone_from(&self.initial);
        }
        let list = rect(x, y + 21., width, area.height() - 21.);
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            ui.set_clip_rect(list);
            ui.spacing_mut().item_spacing.y = 0.;
            ScrollArea::vertical().id_salt(("layers", path)).show_rows(
                ui,
                19.,
                self.layers.len(),
                |ui, range| {
                    for i in range {
                        let mut visible = self.bits.as_bytes()[i] == b'1';
                        let name = &self.layers[i];
                        ui.push_id(i, |ui| {
                            ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                            ui.set_min_height(19.);
                            if ui
                                .checkbox(&mut visible, name)
                                .on_hover_text(name)
                                .changed()
                            {
                                self.bits
                                    .replace_range(i..i + 1, if visible { "1" } else { "0" });
                            }
                        });
                    }
                },
            );
        });
    }
}

// INDD profile records have a little-endian payload length and an ICC big-endian size.
// Do not use unrelated ICC records in linked images or JPEG thumbnails.
fn layout_profiles(path: &Path) -> String {
    let mut buffer = Vec::new();
    if let Ok(file) = std::fs::File::open(path) {
        let _ = file.take(16 << 20).read_to_end(&mut buffer);
    }
    let mut names = Vec::new();
    for (i, _) in buffer
        .windows(4)
        .enumerate()
        .filter(|(_, tag)| *tag == [0x0a, 0x7d, 0, 0])
    {
        let Some(header) = buffer.get(i + 4..i + 36) else {
            break;
        };
        let size = u32::from_le_bytes(header[4..8].try_into().unwrap());
        if !(132..=16 << 20).contains(&size)
            || u32::from_le_bytes(header[..4].try_into().unwrap()) != size + 4
            || u32::from_be_bytes(header[8..12].try_into().unwrap()) != size
        {
            continue;
        }
        let mode = match &header[24..28] {
            b"RGB " => "RGB",
            b"CMYK" => "CMYK",
            _ => continue,
        };
        if let Some(name) = buffer
            .get(i + 12..i + 12 + size as usize)
            .and_then(iksap::icc_description)
        {
            let label = format!("{mode} · {}", name.replace(['\r', '\n', '\t', '\0'], " "));
            if !names.contains(&label) {
                names.push(label);
            }
            if names.len() == 4 {
                break;
            }
        }
    }
    names.join(", ")
}

// Keep one document open while navigating its pages and toggling layers.
// Closing the request pipe disposes the document and its local render engine.
pub struct Session(Child);
impl Session {
    pub fn open(path: &Path, alternate: bool) -> Option<Self> {
        helper(
            path,
            if alternate {
                "--design-alt"
            } else {
                "--design"
            },
        )
        .ok()?
        .stdin(Stdio::piped())
        .spawn()
        .ok()
        .map(Self)
    }
    pub fn render(&mut self, index: usize, bits: &str) -> Option<ColorImage> {
        writeln!(self.0.stdin.as_mut()?, "{index}\t{bits}").ok()?;
        crate::viewer::read_frame(self.0.stdout.as_mut()?)
    }
}

#[test]
fn metadata_keeps_layer_order_and_unknown_sizes() {
    let input = "Document\tNative\tCMYK\tCoated\t\nPage\t90\t50\tFront\nPage\t\t\tBack\nLayer\t1\tArt\nLayer\t0\tCut\nEnd\n";
    let doc = Design::parse(input, false).unwrap();
    assert_eq!(doc.bits, "10");
    assert_eq!(doc.row(0)[3], "Coated");
    assert!(doc.row(1)[1].is_empty());
    assert!(Design::parse(&input.replace("Layer\t1", "Layer\t2"), false).is_err());
    assert!(Design::parse(input.trim_end_matches("End\n"), false).is_err());
}

#[test]
fn layer_click_and_reset_across_artboards() {
    let ctx = Context::default();
    setup(&ctx);
    let input = "Document\tNative\tCMYK\tCoated\t\nPage\t90\t50\tFront\nPage\t90\t50\tBack\nLayer\t1\tArt\nLayer\t0\tCut\nEnd\n";
    let mut doc = Design::parse(input, false).unwrap();
    let frame = |doc: &mut Design, index, events| {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(rect(0., 0., 600., 200.)),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    doc.panel(ui, rect(0., 0., 600., 200.), Path::new("layers.ai"), index);
                });
            },
        );
    };
    let click = |doc: &mut Design, index, pos| {
        frame(doc, index, vec![]);
        for pressed in [true, false] {
            let event = Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(doc, index, vec![Event::PointerMoved(pos), event]);
        }
    };
    click(&mut doc, 0, pos2(307., 62.));
    assert_eq!(doc.bits, "11");
    click(&mut doc, 1, pos2(324., 38.));
    assert_eq!(doc.bits, "01");
    click(&mut doc, 1, pos2(570., 10.));
    assert_eq!(doc.bits, "10");
}
