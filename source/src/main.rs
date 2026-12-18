#![windows_subsystem = "windows"]
mod batch;
mod preview_pdf;
mod review;
mod theme;
mod tray;
mod viewer;

use batch::{Batch, mm};
use eframe::egui::*;
use review::status;
use theme::*;

use std::{collections::HashSet, path::PathBuf};

#[derive(Default)]
struct TableCache {
    revision: Option<(u64, u32, usize, bool)>,
    rows: Vec<TableRow>,
    height: f32,
    layout: Option<(f32, f32, [f32; 6])>,
}

struct TableRow {
    group: bool,
    values: [String; 4],
    file: usize,
    page: usize,
    state: usize,
    cells: [String; 6],
    top: f32,
    height: f32,
    tint: Option<Color32>,
}

fn process_colors<'a>(pages: impl Iterator<Item = &'a iksap::Page>) -> String {
    let (mut rgb, mut cmyk) = (false, false);
    for art in pages.filter_map(|page| page.artwork.as_ref().ok()) {
        rgb |= art.checks.colors.contains("RGB");
        cmyk |= art.checks.colors.contains("CMYK");
    }
    match (rgb, cmyk) {
        (true, true) => "RGB/CMYK (np)",
        (true, false) => "RGB (np)",
        (false, true) => "CMYK (np)",
        _ => "",
    }
    .into()
}

// Use the precision of the mm readout to ignore PDF coordinate rounding.
// Pixel sizes are estimates at one pixel per PDF point, independent of Min. PPI.
fn page_dimensions(size: [f64; 2]) -> ([String; 2], &'static str) {
    if size.iter().all(|n| (n * 100.).round() % 10. == 0.) {
        (size.map(mm), "mm")
    } else {
        (
            size.map(|n| format!("{:.0}", (n * 72. / 25.4).round())),
            "px",
        )
    }
}

#[test]
fn page_units_ignore_rounding_and_change_both_axes_together() {
    assert_eq!(page_dimensions([210.00001, 210.5]).1, "mm");
    assert_eq!(page_dimensions([210.555, 297.]).1, "px");
    assert_eq!(page_dimensions([210.5, 297.01]).1, "px");
    let (dimensions, unit) = page_dimensions([1920., 1080.].map(|n| n * 25.4 / 72.));
    assert_eq!(dimensions, ["1920", "1080"]);
    assert_eq!(unit, "px");
}

fn display_values(page: &iksap::Page, cells: &[String; 6]) -> [String; 4] {
    let ([w, h], unit) = page_dimensions(page.size_mm);
    let size = if page.size_source == "TrimBox" || unit == "px" {
        format!("{w}×{h} {unit}")
    } else {
        String::new()
    };
    let profile = cells[3].trim_end_matches(" (Custom)");
    let profile = if profile.starts_with("No embedded ICC")
        || profile.starts_with("Unrecognized ICC")
        || matches!(profile, "Not specified" | "Unknown" | "—" | "")
    {
        process_colors(std::iter::once(page))
    } else {
        profile.to_owned()
    };
    let ppi = if page.artwork.as_ref().is_ok_and(|a| a.ppi.is_some()) {
        cells[4].clone()
    } else {
        String::new()
    };
    let live = match cells[5].as_str() {
        "Yes" => "Text",
        "No" => "No text",
        _ => "",
    };
    [size, profile, ppi, live.into()]
}

fn column_edges(p: &Painter, rows: &[TableRow], batch: &Batch, x: f32, right: f32) -> [f32; 6] {
    let mut widths = [50_f32, 68., 44., 52.];
    let mut profile_min = 68_f32;
    let mut name_width = 132_f32;
    for row in rows {
        if row.group || row.tint.is_none() {
            let name = batch.files[row.file].name();
            let inset = if row.group { 47. } else { 30. };
            let size = p
                .layout_no_wrap(name, FontId::proportional(14.), Color32::WHITE)
                .size();
            name_width = name_width.max(inset + size.x + 12.);
        }
        for (k, value) in row.values.iter().enumerate() {
            if value.is_empty() {
                continue;
            }
            let width = if k == 1 {
                let fallback = value.ends_with("(np)");
                let size = if fallback { 12. } else { 14. };
                let width = p
                    .layout_no_wrap(value.clone(), FontId::proportional(size), Color32::WHITE)
                    .size()
                    .x;
                if fallback {
                    profile_min = profile_min.max(width + 17.);
                }
                width
            } else {
                value.chars().count() as f32 * 8.
            };
            widths[k] = widths[k].max(width + 17.);
        }
    }
    let available = right - x;
    widths[1] = widths[1].min((available * 0.21).max(profile_min));
    // Keep room for the disclosure arrow and the filename on narrow windows.
    let mut excess = widths.iter().sum::<f32>() + 103. - available;
    for (k, min) in [(1, profile_min), (0, 112.), (2, 70.)] {
        let shrink = excess.max(0.).min((widths[k] - min).max(0.));
        widths[k] -= shrink;
        excess -= shrink;
    }
    let spare = (available - name_width - widths.iter().sum::<f32>()).max(0.);
    let gap = (spare / (1 + widths.iter().filter(|w| **w > 0.).count()) as f32).min(24.);
    let mut edges = [x; 6];
    edges[1] = x + (available - widths.iter().sum::<f32>()).min(name_width + gap);
    for k in 0..4 {
        edges[k + 2] = edges[k + 1] + widths[k] + if widths[k] > 0. { gap } else { 0. };
    }
    edges
}

fn dot_color(colors: &Palette, state: usize) -> Color32 {
    match state {
        0 => colors.muted,
        2 => Color32::from_rgb(227, 177, 24),
        _ => colors.status[state],
    }
}

fn main() -> eframe::Result {
    let mut args = std::env::args_os().skip(1);
    let command = args.next();
    if command.as_deref() == Some(std::ffi::OsStr::new("--quick-batch")) {
        use std::io::{BufRead, Write};
        let mut out = std::io::stdout().lock();
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let Some((limit, path)) = line.split_once('\t') else {
                break;
            };
            let Ok(limit @ 1..=2400) = limit.parse::<u32>() else {
                break;
            };
            let path = PathBuf::from(path);
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
            {
                break;
            }
            let scan = Some(iksap::inspect(&path).map_err(|e| e.to_string()));
            let file = batch::File { path, scan };
            let result = format!(
                "{}\n{}",
                status(&file, limit),
                review::quick_note(&file, limit)
            );
            if out
                .write_all(&(result.len() as u32).to_le_bytes())
                .and_then(|_| out.write_all(result.as_bytes()))
                .and_then(|_| out.flush())
                .is_err()
            {
                break;
            }
        }
        return Ok(());
    }
    let detailed = command.as_deref() == Some(std::ffi::OsStr::new("--preview-check"));
    if detailed || command.as_deref() == Some(std::ffi::OsStr::new("--quick-check")) {
        let Some(limit) = args.next().and_then(|v| v.to_str()?.parse::<u32>().ok()) else {
            std::process::exit(2)
        };
        let Some(path) = args.next().map(std::path::PathBuf::from) else {
            std::process::exit(2)
        };
        if !(1..=2400).contains(&limit)
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        {
            std::process::exit(2)
        }
        let scan = Some(iksap::inspect(&path).map_err(|e| e.to_string()));
        let file = batch::File { path, scan };
        if detailed {
            let mut out = std::io::BufWriter::new(std::io::stdout().lock());
            if review::write_preview(&mut out, &file, limit).is_err() {
                std::process::exit(1);
            }
        } else {
            println!(
                "{}\n{}",
                status(&file, limit),
                review::quick_note(&file, limit)
            );
        }
        return Ok(());
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("--preview-pdf")) {
        let (Some(mode), Some(file)) = (args.next(), args.next()) else {
            std::process::exit(2)
        };
        if preview_pdf::run(std::path::Path::new(&file), &mode.to_string_lossy()).is_err() {
            std::process::exit(1);
        }
        return Ok(());
    }
    if command.is_some_and(|s| s == "--preview-svg") {
        let Some(path) = args.next() else {
            std::process::exit(2)
        };
        if tray::render_svg(std::path::Path::new(&path)).is_err() {
            std::process::exit(1);
        }
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1250., 768.])
            .with_min_inner_size([1000., 570.])
            .with_drag_and_drop(true)
            .with_icon(logo()),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Iksap",
        options,
        Box::new(|cc| {
            setup(&cc.egui_ctx);
            let mut batch = Batch::default();
            let paths = std::env::args_os().skip(1).map(Into::into);
            if paths.len() > 0 {
                batch.add(paths);
            }
            Ok(Box::new(Iksap {
                batch,
                viewer: viewer::Viewer::default(),
                window_theme: WindowTheme::default(),

                page: 0,
                threshold: 300,
                filter: 0,
                expanded: HashSet::new(),
                table: TableCache::default(),

                tray: tray::Tray::new(cc),
            }))
        }),
    )
}

struct Iksap {
    batch: Batch,
    viewer: viewer::Viewer,
    window_theme: WindowTheme,

    page: usize,
    threshold: u32,
    filter: usize,
    expanded: HashSet<PathBuf>,
    table: TableCache,

    tray: tray::Tray,
}

impl eframe::App for Iksap {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        let bg = self.window_theme.sync(ctx, frame);
        let colors = palette(ctx.theme() == Theme::Dark);
        let old = self.batch.files.len();
        self.tray.update(ctx, &mut self.batch.message);
        self.batch.update(ctx);
        CentralPanel::default()
            .frame(Frame::NONE.fill(bg))
            .show(ctx, |ui| {
                let (w, h) = (ui.available_width(), ui.available_height());

                if self.batch.files.len() > old {
                    self.viewer.clear();

                    self.page = 0;
                }
                self.footer(ui, w, h);
                if self.batch.files.is_empty() {
                    self.viewer.clear();
                    self.table = TableCache::default();
                    self.empty(ui, w, h);
                } else {
                    self.results(ui, w, h);
                }
                if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
                    let p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("drop")));
                    let r = ctx.screen_rect().shrink(10.);
                    p.rect_filled(r, 10, bg.gamma_multiply(0.96));
                    border(&p, r, 10, colors.orange);
                    p.text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        "Drop PDFs or folders",
                        FontId::proportional(24.),
                        colors.ink,
                    );
                }
            });
    }
}
fn flat_action(ui: &mut Ui, r: Rect, id: &str, label: &str, hint: &str) -> bool {
    let colors = palette(ui.visuals().dark_mode);
    let resp = ui
        .interact(r, ui.id().with(("flat", id)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let color = if resp.hovered() || resp.has_focus() {
        colors.orange
    } else {
        colors.ink
    };
    let center = r.center();
    if label.is_empty() {
        icon(ui.painter(), center, id, color);
    } else {
        icon(ui.painter(), pos2(r.left() + 14., center.y), id, color);
        text(ui.painter(), r.left() + 30., center.y, label, 14., color);
    }
    let clicked = resp.clicked();
    if !hint.is_empty() {
        resp.on_hover_text(hint);
    }
    clicked
}

impl Iksap {
    fn footer(&mut self, ui: &mut Ui, w: f32, h: f32) {
        let colors = palette(ui.visuals().dark_mode);
        let p = ui.painter().clone();
        let b = &mut self.batch;
        let split = (w * 0.47).max(475.);
        let center = split * 0.5 - 42.;
        if b.files.is_empty() {
            self.filter = 0;
        } else {
            for (index, (state, hint)) in [
                (1, "Passed"),
                (3, "Errors"),
                (2, "Warnings"),
                (0, "All files"),
            ]
            .into_iter()
            .enumerate()
            {
                let pos = pos2(center + 85. + index as f32 * 22., h - 44.);
                let response = ui
                    .interact(
                        Rect::from_center_size(pos, vec2(22., 32.)),
                        ui.id().with(("filter", state)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(hint);
                if response.clicked() {
                    self.filter = state;
                    ui.ctx().request_repaint();
                }
                let color = dot_color(&colors, state);
                p.circle_filled(pos, 5., color);
                if self.filter == state || response.hovered() {
                    p.circle_stroke(pos, 8., (1.3, color));
                }
            }
        }
        text(&p, center - 68., h - 44., "Min. PPI", 14., colors.ink);
        let r = rect(center + 3., h - 60., 65., 32.);
        let previous = self.threshold;
        p.rect_filled(r, 5, colors.grey);
        border(&p, r, 5, colors.line);
        ui.put(
            r.shrink(2.),
            DragValue::new(&mut self.threshold)
                .range(1..=2400)
                .speed(1.)
                .update_while_editing(false),
        );
        if previous != self.threshold {
            self.tray.set_limit(self.threshold);
        }
        if !b.files.is_empty() || b.searching() {
            if flat_action(
                ui,
                rect(split - 115., h - 61., 100., 34.),
                "bin",
                "Clear list",
                "",
            ) {
                b.clear();
                self.expanded.clear();
                self.filter = 0;
                self.viewer.clear();
                self.page = 0;
            } else if !b.files.is_empty()
                && (self.filter == 0 || status(&b.files[b.selected], self.threshold) == self.filter)
                && flat_action(
                    ui,
                    rect(29., h - 61., 94., 34.),
                    "close",
                    "Remove",
                    "Remove selected file",
                )
            {
                self.expanded.remove(&b.files[b.selected].path);
                b.remove();
                self.page = 0;
                self.viewer.clear();
            }
        }
        if !b.searching()
            && !b.files.is_empty()
            && b.done() == b.files.len()
            && !ui.ctx().wants_keyboard_input()
        {
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5)) {
                b.refresh();
                self.viewer.clear();
                self.page = 0;
            } else if ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::C)) {
                b.copy(ui.ctx());
            }
        }
        let message = if b.exporting() {
            "Saving PDF…"
        } else if b.searching() {
            "Finding PDFs…"
        } else {
            &b.message
        };
        let info = rect(32., h - 94., split - 56., 24.);
        fit(
            &p,
            info.left(),
            info.center().y,
            info.width(),
            message,
            FontId::proportional(13.),
            colors.muted,
        );
        if !message.is_empty() {
            ui.interact(info, Id::new("message"), Sense::hover())
                .on_hover_text(message);
        }
    }

    fn empty(&mut self, ui: &mut Ui, w: f32, h: f32) {
        let colors = palette(ui.visuals().dark_mode);
        let p = ui.painter().clone();
        let split = (w * 0.47).max(475.);
        let r = rect(18., 18., split - 28., h - 36.);
        let blank = rect(split + 10., 18., w - split - 28., h - 36.);

        border(&p, blank, 9, colors.line);
        p.text(
            blank.center(),
            Align2::CENTER_CENTER,
            "Preview",
            FontId::proportional(17.),
            colors.muted,
        );
        border(&p, r, 7, colors.line);
        Self::import_buttons(&mut self.batch, ui, r.center() - vec2(0., 25.), true);
    }

    fn import_buttons(batch: &mut Batch, ui: &mut Ui, center: Pos2, large: bool) {
        let colors = palette(ui.visuals().dark_mode);
        for (dir, id, label) in [(-1., "add", "Add PDFs"), (1., "folder", "Open folder")] {
            let clicked = if large {
                let pos = center + vec2(dir * 76., 0.);
                let r = Rect::from_center_size(pos, vec2(136., 94.));
                let response = ui
                    .interact(r, ui.id().with(id), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let color = if response.hovered() || response.has_focus() {
                    colors.orange
                } else {
                    colors.ink
                };
                scaled_icon(ui.painter(), pos - vec2(0., 15.), id, color, 2.);
                ui.painter().text(
                    pos + vec2(0., 24.),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(16.),
                    color,
                );
                response.clicked()
            } else {
                let pos = center + vec2(dir * 21., 0.);
                flat_action(
                    ui,
                    Rect::from_center_size(pos, Vec2::splat(38.)),
                    id,
                    "",
                    label,
                )
            };
            if clicked {
                if id == "add" {
                    batch.pick();
                } else {
                    batch.folder();
                }
                ui.ctx().request_repaint();
            }
        }
    }

    fn results(&mut self, ui: &mut Ui, w: f32, h: f32) {
        let colors = palette(ui.visuals().dark_mode);
        let p = ui.painter().clone();
        let x = 18.;
        let split = (w * 0.47).max(475.);
        let right = split - 10.;
        let b = &mut self.batch;
        // Keep preflight and text layout out of scroll, hover and zoom frames.
        let key = (
            b.revision,
            self.threshold,
            self.filter,
            ui.visuals().dark_mode,
        );
        if self.table.revision != Some(key) {
            let mut rows = Vec::new();
            let mut total_height = 0.;
            let mut tints = colors.groups.into_iter().cycle();
            for (i, f) in b.files.iter().enumerate() {
                let state = status(f, self.threshold);
                if self.filter != 0 && state != self.filter {
                    continue;
                }
                let report = f.scan.as_ref().and_then(|r| r.as_ref().ok());
                let multi = report.is_some_and(|r| r.pages.len() > 1);
                let tint = if multi { tints.next() } else { None };
                let group_index = rows.len();
                let expanded = multi && self.expanded.contains(&f.path);
                let height = if multi { 36. } else { 46. };
                for (j, cells) in f.rows().enumerate() {
                    let values = report
                        .map(|r| display_values(&r.pages[j], &cells))
                        .unwrap_or_default();
                    if multi {
                        if j == 0 {
                            rows.push(TableRow {
                                file: i,
                                page: 0,
                                group: true,
                                state,
                                cells: cells.clone(),
                                values: values.clone(),
                                top: total_height,
                                height: 46.,
                                tint,
                            });
                            total_height += 46.;
                        } else {
                            for (common, value) in rows[group_index].values.iter_mut().zip(&values)
                            {
                                if common != value {
                                    common.clear();
                                }
                            }
                        }
                        if !expanded {
                            continue;
                        }
                    }
                    let state = if multi {
                        let r = report.unwrap();
                        review::page_state(r, &r.pages[j], self.threshold)
                    } else {
                        state
                    };
                    rows.push(TableRow {
                        file: i,
                        page: j,
                        group: false,
                        state,
                        cells,
                        values,
                        top: total_height,
                        height,
                        tint,
                    });
                    total_height += height;
                }
                if multi && let Some(r) = report.filter(|r| review::missing_profile(r)) {
                    rows[group_index].values[1] = process_colors(r.pages.iter());
                }
            }
            self.table = TableCache {
                revision: Some(key),
                rows,
                height: total_height,
                layout: None,
            };
        }
        let rows = &self.table.rows;
        let total_height = self.table.height;
        if let Some(first) = rows.first() {
            if !rows
                .iter()
                .any(|r| (r.file, r.page) == (b.selected, self.page))
            {
                b.selected = first.file;
                self.page = 0;
            }
        }
        let width = right - x;
        let y = if b.message.is_empty() && !b.searching() && !b.exporting() {
            h - 70.
        } else {
            h - 96.
        };
        let scale = ui.ctx().pixels_per_point();
        let xs = match self.table.layout {
            Some((edge, dpi, xs)) if edge == right && dpi == scale => xs,
            _ => {
                let xs = column_edges(&p, rows, b, x, right);
                self.table.layout = Some((right, scale, xs));
                xs
            }
        };
        if rows.is_empty() {
            p.text(
                pos2(x + width * 0.5, (y + 24.) * 0.5),
                Align2::CENTER_CENTER,
                "No matching files",
                FontId::proportional(15.),
                colors.muted,
            );
        }
        for (i, title) in ["FILE", "SIZE", "PROFILE", "PPI", "TEXT"]
            .iter()
            .enumerate()
        {
            let left = xs[i] + if i == 0 { 30. } else { 10. };
            p.text(
                pos2(left, 38.),
                Align2::LEFT_CENTER,
                title,
                FontId::monospace(12.),
                colors.muted,
            );
        }
        let area = rect(x, 56., width, y - 56.);
        let file_count = b.files.len();
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ui.set_clip_rect(area);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ScrollArea::vertical()
                .id_salt(("list", self.filter))
                .auto_shrink([false, false])
                .show_viewport(ui, |ui, viewport| {
                    ui.set_height(total_height + 50.);
                    let origin = ui.max_rect().top();
                    // У файлов разная высота строк. Рисуем только видимые, включая неполные.
                    let first = rows.partition_point(|r| r.top + r.height <= viewport.top());
                    for entry in rows[first..]
                        .iter()
                        .take_while(|r| r.top < viewport.bottom())
                    {
                        let (i, j, state) = (entry.file, entry.page, entry.state);
                        let cells = &entry.cells;
                        let file = &b.files[i];
                        let r = rect(x, origin + entry.top, width, entry.height);
                        let resp =
                            ui.interact(r, ui.id().with((i, j, entry.group)), Sense::click());
                        let expanded = self.expanded.contains(&file.path);
                        let child = entry.tint.is_some() && !entry.group;
                        // egui определяет двойной щелчок по времени даже на разных строках.
                        if resp.double_clicked() && (b.selected, self.page) == (i, j) {
                            b.message = batch::open_pdf(&file.path).err().unwrap_or_default();
                            ui.ctx().request_repaint();
                        }
                        if resp.clicked() && !resp.double_clicked() && entry.group {
                            self.table.revision = None;
                            if expanded {
                                self.expanded.remove(&file.path);
                            } else {
                                self.expanded.insert(file.path.clone());
                            }
                            ui.ctx().request_repaint();
                        }
                        if resp.clicked() {
                            b.selected = i;
                            self.page = j;
                        }
                        let row = ui.painter();
                        let mid = r.center().y;
                        let chosen =
                            (b.selected, self.page) == (i, j) && !(entry.group && expanded);
                        let hot = resp.hovered() || resp.has_focus();
                        if let Some(tint) = entry.tint {
                            row.rect_filled(r, 0, tint);
                            if chosen || hot {
                                let shade =
                                    colors
                                        .shade
                                        .linear_multiply(if chosen { 0.07 } else { 0.035 });
                                row.rect_filled(r, 0, shade);
                            }
                        } else if chosen {
                            row.rect_filled(r, 0, colors.selected);
                        } else if hot {
                            row.rect_filled(r, 0, colors.grey);
                        }
                        if entry.top == 0. {
                            // The first row has no separator above it.
                        } else if !child {
                            line(row, r.left_top(), r.right_top(), colors.line);
                        } else {
                            let faint = colors.shade.linear_multiply(0.06);
                            line(row, pos2(x + 30., r.top()), r.right_top(), faint);
                        }
                        if chosen {
                            row.rect_filled(rect(x, r.top(), 3., r.height()), 0, colors.orange);
                        }
                        let offset = if child { 22. } else { 0. };
                        row.circle_filled(
                            pos2(x + 16. + offset, mid),
                            3.7,
                            dot_color(&colors, state),
                        );
                        let mut name_x = x + 30. + offset;
                        if entry.group {
                            let center = pos2(name_x + 5., mid);
                            let points = if expanded {
                                [vec2(-4., -2.), vec2(0., 2.), vec2(4., -2.)]
                            } else {
                                [vec2(-2., -4.), vec2(2., 0.), vec2(-2., 4.)]
                            };
                            row.add(Shape::line(
                                points.map(|v| center + v).to_vec(),
                                Stroke::new(1.5_f32, colors.ink),
                            ));
                            name_x += 17.;
                        }
                        let name = if child {
                            format!("Page {}", j + 1)
                        } else {
                            file.name()
                        };
                        fit(
                            row,
                            name_x,
                            mid,
                            xs[1] - name_x - 2.,
                            &name,
                            FontId::proportional(14.),
                            colors.ink,
                        );
                        if let Some(Ok(report)) = &file.scan {
                            let page = &report.pages[j];
                            let low = page.artwork.as_ref().is_ok_and(|a| {
                                a.ppi
                                    .is_some_and(|(lo, _)| lo.round() < self.threshold as f64)
                            });
                            for (k, value) in entry.values.iter().enumerate() {
                                if value.is_empty() {
                                    continue;
                                }
                                let l = xs[k + 1] + 10.;
                                let color = if (k == 0 && page.size_source != "TrimBox")
                                    || (k == 1 && review::missing_profile(report))
                                    || (k == 2 && low)
                                    || (k == 3 && cells[5] == "Yes")
                                {
                                    colors.orange
                                } else {
                                    colors.ink
                                };
                                let font = if k == 1 && value.ends_with("(np)") {
                                    FontId::proportional(12.)
                                } else if k == 1 {
                                    FontId::proportional(14.)
                                } else {
                                    FontId::monospace(13.)
                                };
                                if color == colors.orange {
                                    row.rect_filled(
                                        rect(
                                            l - 4.,
                                            mid - 11.,
                                            (value.chars().count() as f32 * 8. + 8.)
                                                .min(xs[k + 2] - l),
                                            22.,
                                        ),
                                        4,
                                        colors.peach,
                                    );
                                }
                                fit(row, l, mid, xs[k + 2] - l - 2., value, font, color);
                            }
                        } else {
                            fit(
                                row,
                                xs[1] + 10.,
                                mid,
                                right - xs[1] - 20.,
                                &cells[0],
                                FontId::proportional(14.),
                                colors.status[state],
                            );
                        }
                        resp.on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_ui(|ui| {
                                ui.label(file.path.display().to_string());
                                if let Some(Ok(report)) = &file.scan {
                                    let page = &report.pages[j];
                                    let [w, h] = page.size_mm;
                                    ui.label(format!("{w:.3} × {h:.3} mm ({})", page.size_source));
                                    if page_dimensions(page.size_mm).1 == "px" {
                                        ui.label("Estimated pixels at 72 PPI");
                                    }
                                    if entry.values[1].ends_with("(np)") {
                                        ui.label(format!("{} · No profile", entry.values[1]));
                                    } else {
                                        ui.label(&cells[3]);
                                    }
                                    if !entry.values[2].is_empty() {
                                        ui.label(format!("{} PPI", cells[4]));
                                    }
                                    let (msg, level) = review::summary(report, j, self.threshold);
                                    ui.colored_label(colors.status[level], msg);
                                }
                            });
                    }
                    Self::import_buttons(b, ui, pos2(x + 52., origin + total_height + 25.), false);
                });
        });
        border(&p, rect(x, 18., width, h - 36.), 7, colors.line);
        if rows.is_empty() || b.files.len() != file_count {
            border(
                &p,
                rect(split + 10., 18., w - split - 28., h - 36.),
                7,
                colors.line,
            );
            self.page = 0;
            self.viewer.clear();
            return;
        }
        let f = &b.files[b.selected];
        let selected = rows
            .iter()
            .find(|r| (r.file, r.page) == (b.selected, self.page))
            .unwrap();
        let cells = &selected.cells;
        let x = split + 10.;
        let right = w - 18.;
        let width = right - x;
        let y = h - 208.;
        let panel = rect(x, 18., width, h - 36.);
        border(&p, panel, 7, colors.line);
        let x = x + 14.;
        let right = right - 14.;
        let width = right - x;
        fit(
            &p,
            x,
            45.,
            width - 42.,
            &f.name(),
            FontId::proportional(17.),
            colors.ink,
        );
        if let Some(Ok(report)) = &f.scan {
            let area = rect(x, 68., width, y - 84.);
            self.viewer
                .show(ui, area, &f.path, self.page, &report.pages[self.page]);
        } else {
            self.viewer.clear();
        }
        let (can_trim, trim_hint) = match &f.scan {
            Some(Ok(report)) => {
                let missing = report
                    .pages
                    .iter()
                    .filter(|p| p.size_source != "TrimBox")
                    .count();
                if missing == report.pages.len() {
                    (false, "No TrimBox. Trim size unknown")
                } else if missing > 0 {
                    (true, "Pages without a TrimBox will stay unchanged")
                } else {
                    (true, "Trim PDF")
                }
            }
            _ => (false, "Preflight required"),
        };
        let trim = rect(right - 32., 29., 32., 32.);
        let trim_clicked = if can_trim && !b.exporting() {
            flat_action(ui, trim, "crop", "", trim_hint)
        } else {
            icon(&p, trim.center(), "crop", Color32::from_gray(165));
            ui.interact(trim, Id::new("disabled-trim"), Sense::hover())
                .on_hover_text(if b.exporting() {
                    "Saving PDF…"
                } else {
                    trim_hint
                });
            false
        };
        let Some(Ok(report)) = &f.scan else {
            fit(
                &p,
                x,
                panel.center().y,
                width,
                &cells[0],
                FontId::monospace(14.),
                colors.ink,
            );
            return;
        };
        review::columns(
            ui,
            rect(x, y, width, h - y - 29.),
            &f.path,
            report,
            self.page,
            cells,
            self.threshold,
        );
        if trim_clicked {
            b.save_trimmed(ui.ctx());
        }
    }
}

#[test]
fn mixed_pdf_rows_keep_group_color_and_click_targets() {
    let ctx = Context::default();
    setup(&ctx);
    ctx.set_theme(Theme::Light);
    let colors = palette(false);
    let mut batch = Batch::default();
    for (name, count) in [("A.pdf", 2), ("B.pdf", 1), ("C.pdf", 2)] {
        let mut report = iksap::inspect("tests/print.pdf").unwrap();
        report.pages.truncate(count);
        batch.files.push(batch::File {
            path: name.into(),
            scan: Some(Ok(report)),
        });
    }
    let mut iksap = Iksap {
        batch,
        viewer: viewer::Viewer::default(),
        window_theme: WindowTheme::default(),

        page: 0,
        threshold: 300,
        filter: 0,
        expanded: HashSet::new(),
        table: TableCache::default(),

        tray: tray::Tray::default(),
    };
    let frame = |app: &mut Iksap, time, events| {
        let input = RawInput {
            screen_rect: Some(rect(0., 0., 1000., 570.)),
            time: Some(time),
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                app.footer(ui, 1000., 570.);
                app.results(ui, 1000., 570.);
            });
        })
    };
    iksap.batch.files[2].path = "tests/print.pdf/missing.pdf".into();
    let output = frame(&mut iksap, 0., vec![]);
    let count_groups = |out: &FullOutput| {
        out.shapes
            .iter()
            .filter(|s| matches!(&s.shape, Shape::Rect(r) if colors.groups.contains(&r.fill)))
            .count()
    };
    assert_eq!(count_groups(&output), 2);
    iksap.filter = 1;
    assert_eq!(count_groups(&frame(&mut iksap, 0.01, vec![])), 0);
    iksap.filter = 0;
    for file in &iksap.batch.files {
        iksap.expanded.insert(file.path.clone());
    }
    let output = frame(&mut iksap, 0.02, vec![]);
    let groups: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Rect(r) if colors.groups.contains(&r.fill) && r.rect.height() == 36. => {
                Some((r.fill, r.rect))
            }
            _ => None,
        })
        .collect();
    assert_eq!(groups.len(), 4);
    assert_eq!(groups[0].0, groups[1].0);
    assert_ne!(groups[1].0, groups[2].0);
    assert_eq!(groups[2].0, groups[3].0);
    assert_eq!(groups[0].1.height(), 36.);
    assert_eq!(groups[2].1.top() - groups[1].1.bottom(), 92.);

    let last = groups[3].1.left_top() + vec2(50., 8.);
    // Проверяем двойной клик без запуска внешнего приложения.
    let click = |iksap: &mut Iksap, pos, time| {
        for (pressed, time) in [(true, time), (false, time + 0.02)] {
            let event = Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(iksap, time, vec![Event::PointerMoved(pos), event]);
        }
    };
    click(&mut iksap, groups[2].1.center(), 0.1);
    click(&mut iksap, last, 0.2);
    assert_eq!((iksap.batch.selected, iksap.page), (2, 1));
    assert!(iksap.batch.message.is_empty());
    click(&mut iksap, last, 2.);
    click(&mut iksap, last, 2.1);
    assert_eq!(iksap.batch.message, "Source PDF not found");

    let output = frame(&mut iksap, 3., vec![]);
    let labels: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) => Some(t.galley.text()),
            _ => None,
        })
        .collect();
    for label in [
        "FILE",
        "SIZE",
        "PROFILE",
        "PPI",
        "TEXT",
        "Page & images",
        "Color",
        "Text",
    ] {
        assert!(labels.contains(&label));
    }
    for hidden in [
        "All checks",
        "TRIM, MM",
        "Findings",
        "Other pages",
        "1/2",
        "Page 2 / 2",
    ] {
        assert!(!labels.contains(&hidden));
    }
    assert!(
        labels
            .iter()
            .any(|label| label.ends_with(" mm") && label.contains('×'))
    );
    assert_eq!((iksap.batch.selected, iksap.page), (2, 1));
    click(&mut iksap, pos2(55., 76.), 4.);
    assert_eq!(count_groups(&frame(&mut iksap, 4.1, vec![])), 4);
    click(&mut iksap, pos2(55., 76.), 5.);
    assert_eq!(count_groups(&frame(&mut iksap, 5.1, vec![])), 6);
    iksap.batch.revision += 1;
    for (i, file) in iksap.batch.files.iter_mut().enumerate() {
        let report = file.scan.as_mut().unwrap().as_mut().unwrap();
        for page in &mut report.pages {
            page.size_source = "TrimBox";
            page.size_mm = [90., 50.];
            page.bleed_mm = Some([3.; 4]);
            let mut art = iksap::Artwork::default();
            art.checks.painted = true;
            page.artwork = Ok(art);
        }
        report.profiles = vec!["ICC".into()];
        if i == 0 {
            report.pages[1].bleed_mm = Some([-1.; 4]);
        }
        if i == 2 {
            report.pages[1].bleed_mm = None;
        }
    }
    for (x, filter, visible) in [(281., 1, 0), (303., 3, 3), (325., 2, 3), (347., 0, 6)] {
        let time = f64::from(x);
        click(&mut iksap, pos2(x, 526.), time);
        assert_eq!(iksap.filter, filter);
        assert_eq!(iksap.batch.files.len(), 3);
        assert_eq!(
            iksap.batch.selected,
            [2, 1, 2, 0][filter],
            "filter {filter}"
        );
        assert_eq!(
            count_groups(&frame(&mut iksap, time + 0.1, vec![])),
            visible
        );
    }
}

#[test]
fn missing_values_leave_empty_cells() {
    let mut report = iksap::inspect("tests/print.pdf").unwrap();
    report.profiles.clear();
    report.pages[1]
        .artwork
        .as_mut()
        .unwrap()
        .checks
        .colors
        .clear();
    let cells = batch::File::checked_rows(&report).nth(1).unwrap();
    assert_eq!(
        display_values(&report.pages[1], &cells),
        ["", "", "", "No text"]
    );
    for (space, expected) in [("RGB", "RGB (np)"), ("CMYK", "RGB/CMYK (np)")] {
        report.pages[1]
            .artwork
            .as_mut()
            .unwrap()
            .checks
            .colors
            .insert(space.into());
        assert_eq!(display_values(&report.pages[1], &cells)[1], expected);
    }
    report.pages[1].artwork = Err("unavailable".into());
    let cells = batch::File::checked_rows(&report).nth(1).unwrap();
    assert_eq!(display_values(&report.pages[1], &cells), ["", "", "", ""]);
}
