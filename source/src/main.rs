#![windows_subsystem = "windows"]
mod batch;
mod preview_pdf;
mod review;
mod theme;
mod tray;

use batch::{Batch, mm};
use eframe::egui::*;
use review::status;
use theme::*;

const SIDE: f32 = 210.;
const FILTERS: [&str; 4] = ["All files", "Passed", "Warnings", "Errors"];
const COLORS: [Color32; 4] = [INK, GREEN, ORANGE, RED];
const GROUP_TINTS: [Color32; 2] =
    [Color32::from_rgb(240, 246, 252), Color32::from_rgb(246, 243, 251)];

struct TableRow {
    file: usize,
    page: usize,
    state: usize,
    page_state: usize,
    cells: [String; 6],
    top: f32,
    height: f32,
    tint: Option<Color32>,
}

fn main() -> eframe::Result {
    let mut args = std::env::args_os().skip(1);
    let command = args.next();
    let detailed = command.as_deref() == Some(std::ffi::OsStr::new("--preview-check"));
    if detailed || command.as_deref() == Some(std::ffi::OsStr::new("--quick-check")) {
        let Some(limit) = args.next().and_then(|v| v.to_str()?.parse::<u32>().ok()) else {
            std::process::exit(2)
        };
        let Some(path) = args.next().map(std::path::PathBuf::from) else { std::process::exit(2) };
        if !(1..=2400).contains(&limit)
            || !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        {
            std::process::exit(2)
        }
        let scan = Some(trimbox::inspect(&path).map_err(|e| e.to_string()));
        let file = batch::File { path, scan };
        if detailed {
            let mut out = std::io::BufWriter::new(std::io::stdout().lock());
            if review::write_preview(&mut out, &file, limit).is_err() {
                std::process::exit(1);
            }
        } else {
            println!("{}\n{}", status(&file, limit), review::quick_note(&file, limit));
        }
        return Ok(());
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("--preview-pdf")) {
        let (Some(mode), Some(file)) = (args.next(), args.next()) else { std::process::exit(2) };
        if preview_pdf::run(std::path::Path::new(&file), &mode.to_string_lossy()).is_err() {
            std::process::exit(1);
        }
        return Ok(());
    }
    if command.is_some_and(|s| s == "--preview-svg") {
        let Some(path) = args.next() else { std::process::exit(2) };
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
        "TrimBox Studio",
        options,
        Box::new(|cc| {
            setup(&cc.egui_ctx);
            let mut batch = Batch::default();
            let paths = std::env::args_os().skip(1).map(Into::into);
            if paths.len() > 0 {
                batch.add(paths);
            }
            Ok(Box::new(Studio {
                batch,
                filter: 0,
                query: String::new(),
                page: 0,
                threshold: 300,
                details: false,
                tray: tray::Tray::new(cc),
            }))
        }),
    )
}

struct Studio {
    batch: Batch,
    filter: usize,
    query: String,
    page: usize,
    threshold: u32,
    details: bool,
    tray: tray::Tray,
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let old = self.batch.files.len();
        self.tray.update(&mut self.batch.message);
        self.batch.update(ctx);
        CentralPanel::default().frame(Frame::NONE.fill(WHITE)).show(ctx, |ui| {
            let (w, h) = (ui.available_width(), ui.available_height());
            self.sidebar(ui, h);
            if self.batch.files.len() > old {
                self.details = false;
                self.filter = 0;
                self.query.clear();
                self.page = 0;
            }
            self.toolbar(ui, w);
            if self.batch.files.is_empty() {
                self.empty(ui, w, h);
            } else {
                self.results(ui, w, h);
            }
            if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
                let p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("drop")));
                let r = ctx.screen_rect().shrink(10.);
                p.rect_filled(r, 10, Color32::from_rgba_unmultiplied(255, 249, 244, 245));
                border(&p, r, 10, ORANGE);
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    "Drop PDFs or folders",
                    FontId::proportional(24.),
                    INK,
                );
            }
        });
    }
}
impl Studio {
    fn sidebar(&mut self, ui: &mut Ui, h: f32) {
        let p = ui.painter().clone();
        let b = &mut self.batch;
        p.rect_filled(rect(0., 0., SIDE, h), 0, GREY);
        line(&p, pos2(SIDE, 0.), pos2(SIDE, h), LINE);
        p.rect_filled(rect(18., 16., 26., 26.), 6, INK);
        for (x, y) in [(25., 23.), (37., 35.)] {
            line(&p, pos2(x - 5., y), pos2(x + 5., y), WHITE);
            line(&p, pos2(x, y - 5.), pos2(x, y + 5.), WHITE);
        }
        p.circle_filled(pos2(31., 29.), 2.3, ORANGE);
        text(&p, 54., 28., "TrimBox", 21., INK);
        mono(&p, 141., 30., "STUDIO", 12., MUTED);
        if action(
            ui,
            rect(14., 77., SIDE - 28., 37.),
            "add",
            "Add PDFs",
            "Ctrl+O",
            true,
        ) {
            b.pick();
        }
        if action(
            ui,
            rect(14., 121., SIDE - 28., 35.),
            "folder",
            "Open folder",
            "",
            true,
        ) {
            b.folder();
            ui.ctx().request_repaint();
        }
        mono(&p, 20., 195., "FILTERS", 12., MUTED);
        let mut counts = [b.files.len(), 0, 0, 0];
        for f in &b.files {
            let n = status(f, self.threshold);
            if n != 0 {
                counts[n] += 1;
            }
        }
        for i in 0..4 {
            let y = 229. + i as f32 * 37.;
            let r = rect(12., y - 17., SIDE - 24., 34.);
            let resp = ui
                .interact(r, Id::new(("filter", i)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                self.filter = i;
                self.query.clear();
            }
            if i == self.filter || resp.hovered() || resp.has_focus() {
                p.rect_filled(r, 5, Color32::from_gray(if i == self.filter { 232 } else { 238 }));
            }
            if i == 0 {
                icon(&p, pos2(30., y), "all", INK);
            } else {
                p.circle_filled(pos2(30., y), 3.7, COLORS[i]);
            }
            text(&p, 48., y, FILTERS[i], 14., INK);
            p.text(
                pos2(SIDE - 24., y),
                Align2::RIGHT_CENTER,
                counts[i].to_string(),
                FontId::monospace(13.),
                MUTED,
            );
        }
        line(&p, pos2(18., 373.), pos2(SIDE - 18., 373.), LINE);
        mono(&p, 20., 401., "PREFLIGHT", 12., MUTED);
        text(&p, 20., 437., "Min. PPI", 14., INK);
        let r = rect(122., 421., 68., 32.);
        p.rect_filled(r, 5, WHITE);
        border(&p, r, 5, LINE);
        ui.put(
            r.shrink(2.),
            DragValue::new(&mut self.threshold)
                .range(1..=2400)
                .speed(1.)
                .update_while_editing(false),
        );
        if action(
            ui,
            rect(14., h - 101., SIDE - 28., 34.),
            "tray",
            "Minimize to tray",
            "",
            !self.tray.running(),
        ) {
            self.tray.start(ui.ctx(), self.threshold);
        }
        if action(
            ui,
            rect(14., h - 57., SIDE - 28., 34.),
            "bin",
            "Clear list",
            "",
            !b.files.is_empty() || b.searching(),
        ) {
            b.clear();
            self.filter = 0;
            self.query.clear();
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, w: f32) {
        let x = SIDE + 24.;
        let p = ui.painter().clone();
        line(&p, pos2(0., 58.), pos2(w, 58.), LINE);
        mono(&p, x, 29., "Preflight", 13., MUTED);
        icon(&p, pos2(x + 83., 29.), "right", MUTED);
        mono(&p, x + 105., 29., FILTERS[self.filter], 13., INK);
        let b = &mut self.batch;
        let ready = !b.searching() && !b.files.is_empty() && b.done() == b.files.len();
        if action(
            ui,
            rect(w - 296., 13., 118., 32.),
            "refresh",
            "Refresh",
            "",
            ready,
        ) {
            b.refresh();
            self.page = 0;
        }
        if action(
            ui,
            rect(w - 170., 13., 146., 32.),
            "copy",
            "Copy table",
            "",
            ready,
        ) {
            b.copy(ui.ctx());
        }
        let message = if b.exporting() {
            "Saving PDF…"
        } else if b.searching() {
            "Finding PDFs…"
        } else {
            &b.message
        };
        let info = rect(x + 240., 13., w - 310. - x - 240., 32.);
        fit(&p, info.left(), 29., info.width(), message, FontId::proportional(13.), MUTED);
        if !message.is_empty() {
            ui.interact(info, Id::new("message"), Sense::hover()).on_hover_text(message);
        }
    }

    fn empty(&mut self, ui: &mut Ui, w: f32, h: f32) {
        let p = ui.painter().clone();
        let r = rect(SIDE + 26., 86., w - SIDE - 52., h - 115.);
        let (x, y) = (r.center().x, r.center().y);
        border(&p, r, 12, LINE);
        for i in -3..=3 {
            let a = pos2(x + i as f32 * 12., y - 84.);
            p.line_segment([a + vec2(-10., 10.), a + vec2(10., -10.)], (1., LINE));
        }
        paper(&p, rect(x - 34., y - 132., 68., 84.));
        p.text(pos2(x, y - 10.), Align2::CENTER_CENTER, "No PDFs", FontId::proportional(23.), INK);
        if action(
            ui,
            rect(x - 91., 25. + y, 182., 38.),
            "add",
            "Choose files",
            "Ctrl+O",
            true,
        ) {
            self.batch.pick();
        }
    }
    fn results(&mut self, ui: &mut Ui, w: f32, h: f32) {
        let p = ui.painter().clone();
        let x = SIDE + 24.;
        let right = w - 24.;
        let b = &mut self.batch;
        text(&p, x, 102., "Artwork", 26., INK);
        mono(
            &p,
            x + 120.,
            104.,
            &format!("{} / {} checked", b.done(), b.files.len()),
            13.,
            MUTED,
        );
        let segments = b.files.len().min(24);
        for n in 0..segments {
            let ready = (n + 1) * b.files.len() <= b.done() * segments;
            p.rect_filled(
                rect(x + 278. + n as f32 * 6., 96., 4., 15.),
                0,
                if ready { INK } else { LINE },
            );
        }
        let search = rect(right - 232., 85., 232., 34.);
        border(&p, search, 6, LINE);
        icon(&p, pos2(right - 213., 102.), "search", MUTED);
        let input = TextEdit::singleline(&mut self.query)
            .id_source("search")
            .hint_text("Search files")
            .font(FontId::monospace(13.))
            .frame(false);
        if ui.put(rect(right - 196., 91., 165., 23.), input).has_focus() {
            border(&p, search, 6, ORANGE);
        }
        if !self.query.is_empty() {
            let c = pos2(right - 16., 102.);
            icon(&p, c, "close", MUTED);
            if ui
                .interact(
                    Rect::from_center_size(c, Vec2::splat(22.)),
                    Id::new("clearQuery"),
                    Sense::click(),
                )
                .clicked()
            {
                self.query.clear();
            }
        }
        let query = self.query.to_lowercase();
        let mut rows = Vec::new();
        let mut total_height = 0.;
        let mut tints = GROUP_TINTS.into_iter().cycle();
        for (i, f) in b.files.iter().enumerate() {
            let name = f.name();
            let state = status(f, self.threshold);
            if (self.filter == 0 || self.filter == state) && name.to_lowercase().contains(&query) {
                let pages = f.rows();
                let (height, tint) =
                    if pages.len() > 1 { (36., tints.next()) } else { (46., None) };
                for (j, cells) in pages.into_iter().enumerate() {
                    let page_state = match &f.scan {
                        Some(Ok(r)) => review::page_state(r, &r.pages[j], self.threshold),
                        _ => state,
                    };
                    rows.push(TableRow {
                        file: i,
                        page: j,
                        state,
                        page_state,
                        cells,
                        top: total_height,
                        height,
                        tint,
                    });
                    total_height += height;
                }
            }
        }
        if rows.is_empty() {
            let msg = if b.done() < b.files.len() {
                "Checking…"
            } else {
                "No matching files"
            };
            text(&p, x, 181., msg, 17., MUTED);
            if ui.put(rect(x, 207., 165., 33.), Button::new("Reset filters")).clicked()
            {
                self.filter = 0;
                self.query.clear();
            }
            return;
        }
        if !rows.iter().any(|r| (r.file, r.page) == (b.selected, self.page)) {
            b.selected = rows[0].file;
            self.page = rows[0].page;
        }
        let width = right - x;
        let y = h - 210.;
        let top = rect(x, 143., width, 36.);
        p.rect_filled(top, CornerRadius { nw: 7, ne: 7, ..Default::default() }, GREY);
        let widths = [0.334, 0.188, 0.23, 0.116, 0.132];
        let mut xs = [x; 6];
        for i in 0..5 {
            xs[i + 1] = xs[i] + width * widths[i];
        }
        for (i, t) in ["FILE", "TRIM, MM", "PROFILE", "PPI", "LIVE TEXT"].iter().enumerate()
        {
            mono(&p, xs[i] + 10., 161., t, 12., MUTED);
        }
        let area = rect(x, 179., width, y - 179.);
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ui.set_clip_rect(area);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ScrollArea::vertical()
                .id_salt(("list", self.filter, &query))
                .auto_shrink([false, false])
                .show_viewport(ui, |ui, viewport| {
                    ui.set_height(total_height);
                    let origin = ui.max_rect().top();
                    // У файлов разная высота строк. Рисуем только видимые, включая неполные.
                    let first = rows.partition_point(|r| r.top + r.height <= viewport.top());
                    for entry in rows[first..].iter().take_while(|r| r.top < viewport.bottom()) {
                        let (i, j, state) = (entry.file, entry.page, entry.state);
                        let cells = &entry.cells;
                        let file = &b.files[i];
                        let r = rect(x, origin + entry.top, width, entry.height);
                        let resp = ui.interact(r, ui.id().with((i, j)), Sense::click());
                        // egui определяет двойной щелчок по времени даже на разных строках.
                        if resp.double_clicked() && (b.selected, self.page) == (i, j) {
                            b.message = batch::open_pdf(&file.path).err().unwrap_or_default();
                            ui.ctx().request_repaint();
                        }
                        if resp.clicked() {
                            b.selected = i;
                            self.page = j;
                        }
                        let row = ui.painter();
                        let mid = r.center().y;
                        let chosen = (b.selected, self.page) == (i, j);
                        let hot = resp.hovered() || resp.has_focus();
                        if let Some(tint) = entry.tint {
                            row.rect_filled(r, 0, tint);
                            if chosen || hot {
                                let shade = Color32::from_black_alpha(if chosen { 12 } else { 6 });
                                row.rect_filled(r, 0, shade);
                            }
                        } else if chosen {
                            row.rect_filled(r, 0, Color32::from_rgb(255, 247, 240));
                        } else if hot {
                            row.rect_filled(r, 0, GREY);
                        }
                        if j == 0 {
                            line(row, r.left_top(), r.right_top(), LINE);
                        } else {
                            let faint = Color32::from_black_alpha(15);
                            line(row, pos2(x + 30., r.top()), r.right_top(), faint);
                        }
                        if chosen {
                            row.rect_filled(rect(x, r.top(), 3., r.height()), 0, ORANGE);
                        }
                        row.circle_filled(
                            pos2(x + 16., mid),
                            3.7,
                            if state == 0 { MUTED } else { COLORS[state] },
                        );
                        let name_end = match &file.scan {
                            Some(Ok(report)) if report.pages.len() > 1 => {
                                let count = report.pages.len();
                                let badge_width = 22. + 14. * count.to_string().len() as f32;
                                let badge = rect(xs[1] - badge_width, mid - 10., badge_width, 20.);
                                row.rect_filled(badge, 4, if chosen { PEACH } else { WHITE });
                                row.text(
                                    badge.center(),
                                    Align2::CENTER_CENTER,
                                    format!("{}/{}", j + 1, count),
                                    FontId::monospace(12.),
                                    COLORS[entry.page_state],
                                );
                                badge.left() - 8.
                            }
                            _ => xs[1] - 1.,
                        };
                        fit(
                            row,
                            x + 30.,
                            mid,
                            name_end - x - 30.,
                            &file.name(),
                            FontId::proportional(14.),
                            INK,
                        );
                        if let Some(Ok(report)) = &file.scan {
                            let page = &report.pages[j];
                            let [w, h] = page.size_mm;
                            let size = if page.size_source == "TrimBox" {
                                format!("{}×{}", mm(w), mm(h))
                            } else {
                                "—".into()
                            };
                            let profile = cells[3].trim_end_matches(" (Custom)");
                            let ppi =
                                if cells[4] == "No images" { "—" } else { &cells[4] };
                            let low = page.artwork.as_ref().is_ok_and(|a| {
                                a.ppi.is_some_and(|(lo, _)| lo.round() < self.threshold as f64)
                            });
                            for (k, value) in
                                [size.as_str(), profile, ppi, &cells[5]].iter().enumerate()
                            {
                                let l = xs[k + 1] + 10.;
                                let color = if (k == 0 && page.size_source != "TrimBox")
                                    || (k == 1 && review::missing_profile(report))
                                    || (k == 2 && low)
                                    || (k == 3 && cells[5] == "Yes")
                                {
                                    ORANGE
                                } else {
                                    INK
                                };
                                let font = if k == 1 {
                                    FontId::proportional(14.)
                                } else {
                                    FontId::monospace(13.)
                                };
                                if color == ORANGE {
                                    row.rect_filled(
                                        rect(
                                            l - 4.,
                                            mid - 11.,
                                            (value.chars().count() as f32 * 8. + 8.)
                                                .min(xs[k + 2] - l),
                                            22.,
                                        ),
                                        4,
                                        PEACH,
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
                                COLORS[state],
                            );
                        }
                        resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_ui(|ui| {
                            ui.label(file.path.display().to_string());
                            if let Some(Ok(report)) = &file.scan {
                                let (msg, color) = review::summary(report, j, self.threshold);
                                ui.colored_label(color, msg);
                            }
                        });
                    }
                });
        });
        border(&p, rect(x, 143., width, y - 143.), 7, LINE);
        let f = &b.files[b.selected];
        let selected = rows.iter().find(|r| (r.file, r.page) == (b.selected, self.page)).unwrap();
        let cells = &selected.cells;
        let detail = rect(x, y + 17., width, 174.);
        border(&p, detail, 9, LINE);
        let mid = y + 44.;
        paper(&p, rect(x + 19., mid - 15., 24., 30.));
        fit(&p, x + 56., mid, width - 545., &f.name(), FontId::proportional(17.), INK);
        if action(
            ui,
            rect(right - 480., mid - 15., 145., 30.),
            "all",
            "All checks",
            "",
            matches!(f.scan, Some(Ok(_))),
        ) {
            self.details = true;
        }
        let (can_trim, trim_hint) = match &f.scan {
            Some(Ok(report)) => {
                let missing = report.pages.iter().filter(|p| p.size_source != "TrimBox").count();
                if missing == report.pages.len() {
                    (false, "No TrimBox. Trim size unknown")
                } else if missing > 0 {
                    (
                        true,
                        "Pages without a TrimBox will stay unchanged",
                    )
                } else {
                    (true, "")
                }
            }
            _ => (false, "Preflight required"),
        };
        let trim_clicked = action(
            ui,
            rect(right - 325., mid - 15., 165., 30.),
            "crop",
            "Trim PDF",
            trim_hint,
            can_trim && !b.exporting(),
        );
        if action(
            ui,
            rect(right - 150., mid - 15., 135., 30.),
            "close",
            "Remove",
            "",
            true,
        ) {
            b.remove();
            self.page = 0;
            return;
        }
        line(&p, pos2(x + 1., mid + 26.), pos2(right - 1., mid + 26.), LINE);
        let sy = mid + 26.;
        let Some(Ok(report)) = &f.scan else {
            fit(&p, x + 20., sy + 49., width - 48., &cells[0], FontId::monospace(14.), INK);
            return;
        };
        let page = &report.pages[self.page];
        let [a, d] = page.size_mm;
        let factor = (102. / a.max(0.001)).min(63. / d.max(0.001));
        let diagram = Rect::from_center_size(
            pos2(x + 87., sy + 60.),
            vec2((a * factor) as f32, (d * factor) as f32),
        );
        if let Some([l, t, r, bt]) = page.bleed_mm {
            let pad = |v: f64| if v > 0. { (v * factor) as f32 + 3. } else { 0. };
            let outer = Rect::from_min_max(
                diagram.min - vec2(pad(l), pad(t)).min(Vec2::splat(14.)),
                diagram.max + vec2(pad(r), pad(bt)).min(Vec2::splat(14.)),
            );
            p.rect_filled(outer, 0, PEACH);
            border(&p, outer, 0, ORANGE);
        }
        p.rect_filled(diagram, 0, WHITE);
        border(&p, diagram, 0, INK);
        mono(&p, diagram.center().x - 6., diagram.center().y, &cells[0], 12., MUTED);
        let split = x + width * 0.55;
        line(&p, pos2(split, sy + 14.), pos2(split, sy + 105.), LINE);
        let (note, accent) = review::summary(report, self.page, self.threshold);
        let (colors, fonts) = review::colors_and_fonts(page);
        let font_color = if page.artwork.as_ref().is_ok_and(|a| !a.checks.missing_fonts.is_empty())
        {
            RED
        } else {
            INK
        };
        let data = [
            (
                x + 174.,
                split,
                "Page",
                format!("{}/{} · {}", self.page + 1, report.pages.len(), page.size_source),
                INK,
            ),
            (x + 174., split, "Size", format!("{} × {} mm", mm(a), mm(d)), INK),
            (
                x + 174.,
                split,
                "Bleed",
                if page.bleed_mm.is_some() {
                    format!("{} mm", cells[2])
                } else {
                    cells[2].clone()
                },
                INK,
            ),
            (split + 20., right, "Colors", colors, INK),
            (split + 20., right, "Fonts", fonts, font_color),
            (split + 20., right, "Preflight", note, accent),
        ];
        for (i, (l, end, key, val, c)) in data.iter().enumerate() {
            let cy = sy + 30. + (i % 3) as f32 * 30.;
            text(&p, *l, cy, key, 14., MUTED);
            fit(&p, l + 82., cy, end - l - 91., val, FontId::monospace(13.), *c);
            let tooltip = if i == 2 {
                format!("{} · left / top / right / bottom", val)
            } else {
                val.clone()
            };
            ui.interact(
                rect(*l, cy - 13., end - l - 10., 26.),
                Id::new(("detail", i)),
                Sense::hover(),
            )
            .on_hover_text(tooltip);
        }
        if self.details {
            self.details =
                review::details(ui.ctx(), &f.name(), report, self.page, cells, self.threshold);
        }
        if trim_clicked {
            b.save_trimmed(ui.ctx());
        }
    }
}

#[test]
fn mixed_pdf_rows_keep_group_color_and_click_targets() {
    let ctx = Context::default();
    setup(&ctx);
    let mut batch = Batch::default();
    for (name, count) in [("A.pdf", 2), ("B.pdf", 1), ("C.pdf", 2)] {
        let mut report = trimbox::inspect("tests/print.pdf").unwrap();
        report.pages.truncate(count);
        batch.files.push(batch::File { path: name.into(), scan: Some(Ok(report)) });
    }
    let mut studio = Studio {
        batch,
        filter: 0,
        query: String::new(),
        page: 0,
        threshold: 300,
        details: false,
        tray: tray::Tray::default(),
    };
    let frame = |app: &mut Studio, time, events| {
        let input = RawInput {
            screen_rect: Some(rect(0., 0., 1000., 570.)),
            time: Some(time),
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| app.results(ui, 1000., 570.));
        })
    };
    let output = frame(&mut studio, 0., vec![]);
    let groups: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Rect(r) if GROUP_TINTS.contains(&r.fill) => Some((r.fill, r.rect)),
            _ => None,
        })
        .collect();
    assert_eq!(groups.len(), 4);
    assert_eq!(groups[0].0, groups[1].0);
    assert_ne!(groups[1].0, groups[2].0);
    assert_eq!(groups[2].0, groups[3].0);
    assert_eq!(groups[0].1.height(), 36.);
    assert_eq!(groups[2].1.top() - groups[1].1.bottom(), 46.);

    // У нижней границы видна только часть последней страницы.
    let last = groups[3].1.left_top() + vec2(50., 8.);
    // Проверяем двойной клик без запуска внешнего приложения.
    studio.batch.files[2].path = "tests/print.pdf/missing.pdf".into();
    let click = |studio: &mut Studio, pos, time| {
        for (pressed, time) in [(true, time), (false, time + 0.02)] {
            let event = Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(studio, time, vec![Event::PointerMoved(pos), event]);
        }
    };
    click(&mut studio, groups[2].1.center(), 0.1);
    click(&mut studio, last, 0.2);
    assert_eq!((studio.batch.selected, studio.page), (2, 1));
    assert!(studio.batch.message.is_empty());
    click(&mut studio, last, 2.);
    click(&mut studio, last, 2.1);
    assert_eq!(studio.batch.message, "Source PDF not found");

    click(&mut studio, pos2(565., 404.), 3.);
    assert!(studio.details);
    frame(&mut studio, 3.2, vec![]);
    let escape = Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    frame(&mut studio, 3.4, vec![escape]);
    assert!(!studio.details);
    assert_eq!((studio.batch.selected, studio.page), (2, 1));
}
