#![windows_subsystem = "windows"]
mod backdrop;
mod batch;
mod design;
mod meter;
mod pane;
mod psd;
mod preview_pdf;
mod raster;
mod review;
mod standalone;
mod theme;
mod tiles;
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
    layout: Option<ColumnMetrics>,
}

struct TableRow {
    group: bool,
    values: [String; 4],
    file: usize,
    page: usize,
    state: usize,
    file_state: usize,
    cells: [String; 6],
    top: f32,
    height: f32,
    child: bool,
}

fn selected_row(rows: &[TableRow], file: usize, page: usize) -> Option<usize> {
    let target = (file, page);
    rows.partition_point(|r| (r.file, r.page) <= target)
        .checked_sub(1)
        .filter(|&i| (rows[i].file, rows[i].page) == target)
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

struct ColumnMetrics {
    scale: f32,
    widths: [f32; 4],
    profile_min: f32,
    name_width: f32,
}

impl ColumnMetrics {
    fn measure(&mut self, p: &Painter, rows: &[TableRow], batch: &Batch) {
        let Self {
            widths,
            profile_min,
            name_width,
            ..
        } = self;
        for row in rows {
            if !row.child {
                let name = batch.files[row.file].name();
                let inset = if row.group { 31. } else { 14. };
                let size = p
                    .layout_no_wrap(name, FontId::proportional(14.), Color32::WHITE)
                    .size();
                *name_width = name_width.max(inset + size.x + 12.);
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
                        *profile_min = profile_min.max(width + 17.);
                    }
                    width
                } else {
                    value.chars().count() as f32 * 8.
                };
                widths[k] = widths[k].max(width + 17.);
            }
        }
    }

    fn edges(&self, x: f32, right: f32) -> [f32; 6] {
        let Self {
            mut widths,
            profile_min,
            name_width,
            ..
        } = *self;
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
            let result = review::quick_check(&path, limit);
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
        if detailed {
            let scan = Some(batch::inspect(&path));
            let file = batch::File { path, scan };
            let mut out = std::io::BufWriter::new(std::io::stdout().lock());
            if review::write_preview(&mut out, &file, limit).is_err() {
                std::process::exit(1);
            }
        } else {
            println!("{}", review::quick_check(&path, limit));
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
    if command
        .as_deref()
        .is_some_and(|s| s == "--explorer-viewer" || s == "--viewer")
    {
        let linked = command.as_deref().is_some_and(|s| s == "--explorer-viewer");
        let limit = if linked {
            args.next()
                .and_then(|n| n.to_str()?.parse().ok())
                .unwrap_or(300)
        } else {
            300
        };
        let Some(file) = args.next() else {
            std::process::exit(2)
        };
        return standalone::run(file.into(), limit, linked);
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
    #[cfg(windows)]
    if std::env::args_os().len() == 1 && tray::restore_running() {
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
                backdrop: Default::default(),
                viewer: viewer::Viewer::default(),
                window_theme: WindowTheme::default(),

                page: 0,
                threshold: 300,
                filter: 0,
                expanded: HashSet::new(),
                table: TableCache::default(),
                view: Default::default(),
                thumbs: Default::default(),

                tray: tray::Tray::new(cc),
            }))
        }),
    )
}

struct Iksap {
    batch: Batch,
    backdrop: backdrop::Backdrop,
    viewer: viewer::Viewer,
    window_theme: WindowTheme,

    page: usize,
    threshold: u32,
    filter: usize,
    expanded: HashSet<PathBuf>,
    table: TableCache,
    view: tiles::View,
    thumbs: tiles::Thumbs,

    tray: tray::Tray,
}

impl eframe::App for Iksap {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        let bg = self.window_theme.sync(ctx, frame);
        let colors = palette(ctx.theme() == Theme::Dark);
        let old = self.batch.files.len();
        self.tray.update(ctx, &mut self.batch.message);
        while let Some(files) = self.tray.selection() {
            self.filter = 0;
            match files {
                tray::Import::Selection(paths) => self.batch.add_files(paths),
                tray::Import::Copy(copy) => self.batch.insert_copy(copy),
            }
        }
        self.batch.update(ctx);
        if let Some(copy) = self.batch.completed.take() {
            self.filter = 0;
            self.batch.insert_copy(copy);
            ctx.request_repaint();
        }
        if self.tray.hidden() && !ctx.input(|i| i.viewport().close_requested()) {
            if self.batch.files.len() > old { self.page = 0; }
            self.viewer = Default::default();
            self.thumbs = Default::default();
            self.backdrop.reset();
            return;
        }
        CentralPanel::default()
            .frame(Frame::NONE.fill(bg))
            .show(ctx, |ui| {
                let (w, h) = (ui.available_width(), ui.available_height());

                if self.batch.files.len() > old {
                    self.page = 0;
                }
                self.footer(ui, w, h);
                if self.batch.files.is_empty() {
                    self.viewer.clear();
                    self.table = TableCache::default();
                    self.thumbs = Default::default();
                    self.empty(ui, w, h);
                } else {
                    self.backdrop.reset();
                    self.results(ui, w, h, self.batch.files.len() > old);
                }
                if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
                    let p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("drop")));
                    let r = ctx.screen_rect().shrink(10.);
                    p.rect_filled(r, 10, bg.gamma_multiply(0.96));
                    border(&p, r, 10, colors.status[1].text);
                    p.text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        "Drop documents, images or folders",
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
        colors.status[1].text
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
            return;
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
                let color = colors.status[state].accent;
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
                self.thumbs = Default::default();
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
                self.thumbs = Default::default();
                self.viewer.clear();
                self.page = 0;
            } else if ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Copy)))
                || ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::C))
            {
                b.copy(ui.ctx());
            }
        }
        let message = if b.exporting() {
            "Saving…"
        } else if b.searching() {
            "Finding documents…"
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
        let center = pos2(w * 0.5, h * 0.5);
        self.backdrop.paint(ui, center);
        Self::import_buttons(&mut self.batch, ui, center, true);
        let message = if self.batch.searching() {
            "Finding files…"
        } else {
            &self.batch.message
        };
        if !message.is_empty() {
            fit(
                ui.painter(),
                32.,
                h - 42.,
                w - 64.,
                message,
                FontId::proportional(13.),
                colors.muted,
            );
        }
    }

    fn import_buttons(batch: &mut Batch, ui: &mut Ui, center: Pos2, large: bool) {
        let colors = palette(ui.visuals().dark_mode);
        for (dir, id, label) in [(-1., "add", "Add files"), (1., "folder", "Open folder")] {
            let clicked = if large {
                let pos = center + vec2(dir * 76., 0.);
                let r = Rect::from_center_size(pos, vec2(136., 94.));
                let response = ui
                    .interact(r, ui.id().with(id), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let color = if response.hovered() || response.has_focus() {
                    colors.status[1].text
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

    fn results(&mut self, ui: &mut Ui, w: f32, h: f32, reveal: bool) {
        let colors = palette(ui.visuals().dark_mode);
        let p = ui.painter().clone();
        let x = 18.;
        let split = (w * 0.47).max(475.);
        let right = split - 10.;
        let switched = self.view.buttons(ui, x, &colors);
        let grid = self.view != tiles::View::Table;
        let width = right - x;
        let (cols, pitch) = self.view.layout(width);
        if grid || switched {
            self.thumbs.poll(ui.ctx());
        }
        let b = &mut self.batch;
        // Keep preflight and text layout out of scroll, hover and zoom frames.
        let key = (
            b.revision,
            self.threshold,
            self.filter,
            ui.visuals().dark_mode,
        );
        if self.table.revision != Some(key) {
            // With a flat list, a completed scan replaces exactly one pending row.
            // Fall back to the full layout on structural changes or missed polls.
            let patch = self.filter == 0 && self.expanded.is_empty()
                && self.table.rows.len() == b.files.len()
                && self.table.revision.is_some_and(|(rev, ppi, filter, dark)| {
                    (rev + b.checked.len() as u64, ppi, filter, dark) == key
                });
            let mut rows = Vec::new();
            let mut total_height = 0.;
            let count = if patch { b.checked.len() } else { b.files.len() };
            for n in 0..count {
                let i = if patch { b.checked[n] } else { n };
                let f = &b.files[i];
                let file_state = status(f, self.threshold);
                if self.filter != 0 && file_state != self.filter {
                    continue;
                }
                let report = f.pdf();
                let design = f.design();
                let multi = report.is_some_and(|r| r.pages.len() > 1)
                    || design.is_some_and(|d| d.boards.len() > 1);
                let group_index = rows.len();
                let expanded = multi && self.expanded.contains(&f.path);
                let height = if multi { 36. } else { 46. };
                for (j, cells) in f.rows().enumerate() {
                    let values = if let Some(r) = report {
                        display_values(&r.pages[j], &cells)
                    } else if design.is_some() || f.raster().is_some() {
                        [
                            cells[1].clone(),
                            cells[3].clone(),
                            cells[4].clone(),
                            String::new(),
                        ]
                    } else {
                        Default::default()
                    };
                    if multi {
                        if j == 0 {
                            rows.push(TableRow {
                                file: i,
                                page: 0,
                                group: true,
                                state: file_state,
                                file_state,
                                cells: cells.clone(),
                                values: values.clone(),
                                top: total_height,
                                height: 46.,
                                child: false,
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
                    let state = if let Some(r) = report.filter(|_| multi) {
                        review::page_state(r, &r.pages[j], self.threshold)
                    } else {
                        file_state
                    };
                    rows.push(TableRow {
                        file: i,
                        page: j,
                        group: false,
                        state,
                        file_state,
                        cells,
                        values,
                        top: total_height,
                        height,
                        child: multi,
                    });
                    total_height += height;
                }
                if multi && let Some(r) = report.filter(|r| review::missing_profile(r)) {
                    rows[group_index].values[1] = process_colors(r.pages.iter());
                }
            }
            if patch {
                if let Some(layout) = &mut self.table.layout {
                    layout.measure(&p, &rows, b);
                }
                for mut row in rows {
                    let index = row.file;
                    row.top = self.table.rows[index].top;
                    self.table.rows[index] = row;
                }
            } else {
                self.table.rows = rows;
                self.table.height = total_height;
                self.table.layout = None;
            }
            self.table.revision = Some(key);
        }
        let rows = &self.table.rows;
        let total_height = if grid { rows.len().div_ceil(cols) as f32 * pitch } else { self.table.height };
        // An expanded heading and its first page refer to the same selection.
        let current = selected_row(rows, b.selected, self.page);
        let mut scroll_target = current.filter(|_| reveal || switched);
        if !rows.is_empty() {
            let mut index = current.unwrap_or(0);
            if !ui.ctx().wants_keyboard_input() {
                let step = ui.input_mut(|input| {
                    if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
                        cols as isize
                    } else if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
                        -(cols as isize)
                    } else if grid && input.consume_key(Modifiers::NONE, Key::ArrowRight) {
                        1
                    } else if grid && input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                        -1
                    } else {
                        0
                    }
                });
                if step != 0 {
                    let mut next = index;
                    while let Some(row) = rows.get(next.wrapping_add_signed(step)) {
                        next = next.wrapping_add_signed(step);
                        if (row.file, row.page) != (rows[index].file, rows[index].page) {
                            index = next;
                            break;
                        }
                    }
                    if rows[index].group
                        && rows
                            .get(index + 1)
                            .is_some_and(|r| r.file == rows[index].file)
                    {
                        index += 1;
                    }
                    scroll_target = Some(index);
                }
            }
            b.selected = rows[index].file;
            self.page = rows[index].page;
        }
        let y = if b.message.is_empty() && !b.searching() && !b.exporting() {
            h - 70.
        } else {
            h - 96.
        };
        let scale = ui.ctx().pixels_per_point();
        let xs = if grid {
            [x; 6]
        } else {
            if self.table.layout.as_ref().is_some_and(|layout| layout.scale != scale) {
                self.table.layout = None;
            }
            self.table.layout.get_or_insert_with(|| {
                let mut metrics = ColumnMetrics {
                    scale, widths: [50., 68., 44., 52.], profile_min: 68., name_width: 132.,
                };
                metrics.measure(&p, rows, b);
                metrics
            }).edges(x, right)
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
            .take(if grid { 1 } else { 5 })
            .enumerate()
        {
            let left = xs[i] + 10.;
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
            style_file_scrollbar(ui, &colors);
            ScrollArea::vertical()
                .id_salt(("list", self.filter, self.view))
                .auto_shrink([false, false])
                .show_viewport(ui, |ui, viewport| {
                    ui.set_height(total_height + 50.);
                    let origin = ui.max_rect().top();
                    let bounds = |i: usize| {
                        if grid {
                            let cell = width / cols as f32;
                            rect(x + (i % cols) as f32 * cell, origin + (i / cols) as f32 * pitch, cell, pitch).shrink(3.)
                        } else {
                            rect(x, origin + rows[i].top, width, rows[i].height)
                        }
                    };
                    if let Some(index) = scroll_target {
                        ui.scroll_to_rect(bounds(index), None);
                    }
                    // У файлов разная высота строк. Рисуем только видимые, включая неполные.
                    let first = if grid { (viewport.top() / pitch) as usize * cols }
                        else { rows.partition_point(|r| r.top + r.height <= viewport.top()) };
                    let mut tiles = tiles::TileBatch::default();
                    for (index,entry) in rows.iter().enumerate().skip(first) {
                        let r = bounds(index);
                        if r.top() >= origin + viewport.bottom() { break; }
                        let (i, j, state) = (entry.file, entry.page, entry.state);
                        let cells = &entry.cells;
                        let file = &b.files[i];
                        let resp =
                            ui.interact(r, ui.id().with((i, j, entry.group)), Sense::click());
                        let expanded = self.expanded.contains(&file.path);
                        let child = entry.child;
                        // egui определяет двойной щелчок по времени даже на разных строках.
                        if resp.double_clicked()
                            && (b.selected, self.page) == (i, j)
                            && file
                                .path
                                .extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                        {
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
                        let tone = colors.status[state];
                        let fill = if chosen {
                            tone.selected
                        } else if hot {
                            tone.hover_fill()
                        } else {
                            tone.fill
                        };
                        row.rect_filled(r, if grid { 7 } else { 0 }, fill);
                        if !grid && entry.top > 0. {
                            let start = if child { x + 30. } else { x };
                            let separator = tone
                                .fill
                                .lerp_to_gamma(tone.text, if child { 0.10 } else { 0.16 });
                            line(row, pos2(start, r.top()), r.right_top(), separator);
                        }
                        if chosen {
                            let edge = fill.lerp_to_gamma(tone.accent, 0.72);
                            border(row, r.shrink(2.), 6, edge);
                        }
                        if grid {
                            self.thumbs.draw(ui, r, file, entry, expanded, tone.text, &self.viewer, &mut tiles);
                        } else {
                            let mut name_x = x + if child { 36. } else { 14. };
                            if entry.group {
                                let center = pos2(name_x + 5., mid);
                                let points = if expanded {
                                    [vec2(-4., -2.), vec2(0., 2.), vec2(4., -2.)]
                                } else {
                                    [vec2(-2., -4.), vec2(2., 0.), vec2(-2., 4.)]
                                };
                                row.add(Shape::line(
                                    points.map(|v| center + v).to_vec(),
                                    Stroke::new(1.5_f32, tone.text),
                                ));
                                name_x += 17.;
                            }
                            let name = if child {
                                file.design()
                                    .map_or_else(|| format!("Page {}", j + 1), |d| d.label(j))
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
                                tone.text,
                            );
                            if matches!(file.scan, Some(Ok(_))) {
                                let page = file.pdf().map(|r| &r.pages[j]);
                                let low = page.is_some_and(|page| {
                                    page.artwork.as_ref().is_ok_and(|a| {
                                        a.ppi
                                            .is_some_and(|(lo, _)| lo.round() < self.threshold as f64)
                                    })
                                });
                                for (k, value) in entry.values.iter().enumerate() {
                                    if value.is_empty() {
                                        continue;
                                    }
                                    let l = xs[k + 1] + 10.;
                                    let flagged = (k == 0
                                        && page.is_some_and(|p| p.size_source != "TrimBox"))
                                        || (k == 1 && file.pdf().is_some_and(review::missing_profile))
                                        || (k == 2 && low)
                                        || (k == 3 && cells[5] == "Yes");
                                    let font = if k == 1 && value.ends_with("(np)") {
                                        FontId::proportional(12.)
                                    } else if k == 1 {
                                        FontId::proportional(14.)
                                    } else {
                                        FontId::monospace(13.)
                                    };
                                    let width = xs[k + 2] - l - 2.;
                                    if flagged {
                                        issue(row, pos2(l, mid), width - 5., value, font, colors.cell_issue(state));
                                    } else {
                                        fit(row, l, mid, width, value, font, tone.text);
                                    }
                                }
                            } else if file.scan.is_some() {
                                issue(
                                    row,
                                    pos2(xs[1] + 10., mid),
                                    right - xs[1] - 20.,
                                    &cells[0],
                                    FontId::proportional(14.),
                                    colors.issue,
                                );
                            } else {
                                fit(
                                    row,
                                    xs[1] + 10.,
                                    mid,
                                    right - xs[1] - 20.,
                                    &cells[0],
                                    FontId::proportional(14.),
                                    tone.text,
                                );
                            }
                        }
                        resp.on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_ui(|ui| {
                                ui.label(file.path.display().to_string());
                                if let Some(image) = file.raster() {
                                    ui.label(image.summary(self.threshold));
                                }
                                if let Some(d) = file.design() {
                                    if !d.boards[j].name.is_empty() {
                                        ui.label(&d.boards[j].name);
                                    }
                                    if !d.profile.is_empty() {
                                        ui.label(&d.profile);
                                    }
                                    if !d.notice.is_empty() {
                                        ui.label(&d.notice);
                                    }
                                }
                                if let Some(report) = file.pdf() {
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
                                    ui.colored_label(colors.status[level].text, msg);
                                }
                            });
                    }
                    if grid { tiles.paint(ui.painter()); }
                    Self::import_buttons(b, ui, pos2(x + 52., origin + total_height + 25.), false);
                });
        });
        self.thumbs.finish_frame(ui.ctx());
        border(&p, rect(x, 18., width, h - 36.), 7, colors.line);
        if rows.is_empty() || b.files.len() != file_count {
            border(
                &p,
                rect(split + 10., 18., w - split - 28., h - 36.),
                7,
                colors.line,
            );
            self.page = 0;
            return;
        }
        let selected = selected_row(rows, b.selected, self.page).unwrap();
        let neighbor = |row: &TableRow| {
            let file = &b.files[row.file];
            ((row.file, row.page) != (b.selected, self.page) && file.pdf().is_some())
                .then_some((row.file, row.page))
        };
        let neighbors = [
            rows[selected + 1..].iter().take(2).find_map(neighbor),
            rows[..selected].iter().rev().take(2).find_map(neighbor),
        ];
        let before = self.page;
        pane::show(
            ui,
            b,
            &mut self.viewer,
            &mut self.page,
            self.threshold,
            rect(split + 10., 18., w - split - 28., h - 36.),
            &rows[selected].cells,
            rows[selected].file_state,
            neighbors,
            None,
        );
        if self.page != before && self.expanded.insert(b.files[b.selected].path.clone()) {
            self.table.revision = None;
        }
    }
}

#[test]
fn import_hover_uses_passed_text_for_icon_and_label() {
    let ctx = Context::default();
    setup(&ctx);
    let mut batch = Batch::default();
    let center = pos2(500., 285.);
    for mode in [Theme::Light, Theme::Dark] {
        ctx.set_theme(mode);
        let green = palette(mode == Theme::Dark).status[1].text;
        for x in [424., 576.] {
            let mut draw = || {
                let input = RawInput {
                    screen_rect: Some(rect(0., 0., 1000., 570.)),
                    events: vec![Event::PointerMoved(pos2(x, 270.))],
                    ..Default::default()
                };
                ctx.run(input, |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        Iksap::import_buttons(&mut batch, ui, center, true);
                    });
                })
            };
            draw(); // Register the hit areas before checking hover.
            let frame = draw();
            let shapes = ctx.tessellate(frame.shapes, frame.pixels_per_point);
            for label in [false, true] {
                assert!(shapes.iter().any(|s| matches!(&s.primitive,
                    epaint::Primitive::Mesh(m) if m.vertices.iter().any(|v|
                        (v.pos.x - x).abs() < 60. && (v.pos.y > 292.) == label && v.color == green
                    )
                )), "{mode:?} x={x} label={label}");
            }
        }
    }
}

#[test]
fn mixed_pdf_rows_show_status_and_keep_click_targets() {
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
            scan: Some(Ok(batch::Document::Pdf(report, Default::default()))),
        });
    }
    let mut iksap = Iksap {
        batch,
        backdrop: Default::default(),
        viewer: viewer::Viewer::default(),
        window_theme: WindowTheme::default(),

        page: 0,
        threshold: 300,
        filter: 0,
        expanded: HashSet::new(),
        table: TableCache::default(),
        view: Default::default(),
        thumbs: Default::default(),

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
                app.results(ui, 1000., 570., false);
            });
        })
    };
    iksap.batch.files[2].path = "tests/print.pdf/missing.pdf".into();
    iksap.viewer.mock_page(&ctx, &iksap.batch.files[0].path);
    for mode in [Theme::Dark, Theme::Light] {
        ctx.set_theme(mode);
        let theme = palette(mode == Theme::Dark);
        let rendered = frame(&mut iksap, 0., vec![]);
        let has_fill = |fill: Color32, height: f32, right: bool| {
            rendered.shapes.iter().any(|s| {
                matches!(&s.shape, Shape::Rect(r)
                    if r.fill == fill && (r.rect.height()-height).abs() < 0.01 && (r.rect.left() > 475.) == right
                        && (height > 22. || (r.stroke.width == 1. && r.stroke.color != fill)))
            })
        };
        assert!(has_fill(theme.status[3].selected, 46., false));
        assert!(rendered.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r)
            if r.rect.left() < 475. && r.rect.height() == 42. && r.stroke.width == 1.
                && r.stroke.color == theme.status[3].selected.lerp_to_gamma(theme.status[3].accent, 0.72))));
        assert!(has_fill(theme.status[3].fill, 22., true));
        assert!(has_fill(theme.status[3].fill, 18., true));
        assert!(has_fill(theme.warning.fill, 18., true));
        assert!(has_fill(theme.issue.fill, 22., false));
    }
    let output = frame(&mut iksap, 0., vec![]);
    let hover = frame(
        &mut iksap,
        0.0001,
        vec![Event::PointerMoved(pos2(730., 180.))],
    );
    assert!(
        hover
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="C 100%"))
    );
    let count_rows = |out: &FullOutput| {
        out.shapes
            .iter()
            .filter(|s| matches!(&s.shape, Shape::Rect(r) if r.rect.height() >= 36. && colors.status.iter().any(|t| [t.fill, t.hover_fill(), t.selected].contains(&r.fill))))
            .count()
    };
    assert_eq!(count_rows(&output), 3);
    let arrow = |app: &mut Iksap, key, time| {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(app, time, vec![event(true), event(false)]);
        (app.batch.selected, app.page)
    };
    assert_eq!(arrow(&mut iksap, Key::ArrowUp, 0.001), (0, 0));
    assert_eq!(arrow(&mut iksap, Key::ArrowDown, 0.002), (1, 0));
    assert_eq!(arrow(&mut iksap, Key::ArrowDown, 0.003), (2, 0));
    assert_eq!(arrow(&mut iksap, Key::ArrowDown, 0.004), (2, 0));
    assert_eq!(arrow(&mut iksap, Key::ArrowUp, 0.005), (1, 0));
    iksap.filter = 1;
    assert_eq!(count_rows(&frame(&mut iksap, 0.01, vec![])), 0);
    iksap.filter = 0;
    for file in &iksap.batch.files {
        iksap.expanded.insert(file.path.clone());
    }
    let output = frame(&mut iksap, 0.02, vec![]);
    assert_eq!(arrow(&mut iksap, Key::ArrowUp, 0.03), (0, 1));
    assert_eq!(arrow(&mut iksap, Key::ArrowUp, 0.04), (0, 0));
    assert_eq!(arrow(&mut iksap, Key::ArrowDown, 0.05), (0, 1));
    let groups: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Rect(r)
                if colors.status.iter().any(|t| t.fill == r.fill) && r.rect.height() == 36. =>
            {
                Some((r.fill, r.rect))
            }
            _ => None,
        })
        .collect();
    assert_eq!(groups.len(), 4);
    assert_eq!(groups[0].0, colors.status[3].fill);
    assert_eq!(groups[1].0, colors.status[2].fill);
    assert_eq!(groups[0].0, groups[2].0);
    assert_eq!(groups[1].0, groups[3].0);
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
        "Page & print",
        "Errors",
        "Color & text",
        "Spot inks",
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
    assert_eq!(count_rows(&frame(&mut iksap, 4.1, vec![])), 5);
    click(&mut iksap, pos2(55., 76.), 5.);
    assert_eq!(count_rows(&frame(&mut iksap, 5.1, vec![])), 7);
    iksap.batch.revision += 1;
    for (i, file) in iksap.batch.files.iter_mut().enumerate() {
        let Some(Ok(batch::Document::Pdf(report, _))) = &mut file.scan else {
            unreachable!()
        };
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
    for (x, filter, visible) in [(281., 1, 1), (303., 3, 3), (325., 2, 3), (347., 0, 7)] {
        let time = f64::from(x);
        click(&mut iksap, pos2(x, 526.), time);
        assert_eq!(iksap.filter, filter);
        assert_eq!(iksap.batch.files.len(), 3);
        assert_eq!(
            iksap.batch.selected,
            [2, 1, 2, 0][filter],
            "filter {filter}"
        );
        let output = frame(&mut iksap, time + 0.1, vec![]);
        assert_eq!(count_rows(&output), visible);
        let badge = ["Warnings", "Passed", "Warnings", "Errors"][filter];
        assert!(
            output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t)
            if t.galley.text() == badge && t.pos.y < 60.))
        );
    }
    iksap.expanded.clear();
    iksap.table.revision = None;
    iksap.batch.selected = 0;
    iksap.page = 0;
    click(&mut iksap, pos2(95., 38.), 400.);
    assert!(iksap.view == tiles::View::Medium);
    assert_eq!(arrow(&mut iksap, Key::ArrowRight, 401.), (1, 0));
    click(&mut iksap, pos2(118., 38.), 402.);
    assert!(iksap.view == tiles::View::Large);
    assert_eq!(iksap.batch.selected, 1);
    assert_eq!(arrow(&mut iksap, Key::ArrowLeft, 403.), (0, 0));
    assert_eq!(arrow(&mut iksap, Key::ArrowDown, 404.), (2, 0));
    assert_eq!(arrow(&mut iksap, Key::ArrowUp, 405.), (0, 0));
    click(&mut iksap, pos2(110., 130.), 406.);
    assert!(iksap.expanded.contains(&iksap.batch.files[0].path));
    let first_tile_y = |output: &FullOutput| {
        output.shapes.iter().find_map(|s| match &s.shape {
            Shape::Rect(r) if r.rect.left() < 30. && r.rect.height() == 202. => Some(r.rect.top()),
            _ => None,
        }).unwrap()
    };
    let before_scroll = frame(&mut iksap, 406.1, vec![]);
    frame(&mut iksap, 406.2, vec![
        Event::PointerMoved(pos2(100., 160.)),
        Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., -80.),
            modifiers: Modifiers::NONE,
        },
    ]);
    let after_scroll = frame(&mut iksap, 406.3, vec![]);
    assert!(first_tile_y(&after_scroll) < first_tile_y(&before_scroll));
    click(&mut iksap, pos2(72., 38.), 407.);
    assert!(iksap.view == tiles::View::Table);
    assert_eq!(iksap.table.rows.len(), 5);
    // A background result may turn a pending row into a collapsed multi-page file.
    iksap.expanded.clear();
    iksap.table.revision = None;
    let report = iksap.batch.files[2].scan.take();
    frame(&mut iksap, 408., vec![]);
    let first = iksap.table.rows[0].cells[1].as_ptr();
    iksap.batch.files[2].scan = report;
    iksap.batch.checked = vec![2];
    iksap.batch.revision += 1;
    frame(&mut iksap, 409., vec![]);
    assert_eq!(iksap.table.rows[0].cells[1].as_ptr(), first);
    assert!(iksap.table.rows[2].group);
    assert_eq!(iksap.table.rows[2].top, 92.);
    let edges = iksap.table.layout.as_ref().unwrap().edges(18., 465.);
    iksap.table.revision = None;
    frame(&mut iksap, 410., vec![]);
    assert_eq!(iksap.table.layout.as_ref().unwrap().edges(18., 465.), edges);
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
