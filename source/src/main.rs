#![windows_subsystem = "windows"]
mod batch;
mod theme;

use batch::{Batch, File, mm};
use eframe::egui::*;
use theme::*;

const SIDE: f32 = 210.;
const FILTERS: [&str; 4] = ["Все файлы", "Без замечаний", "Проверить", "Ошибки"];
const COLORS: [Color32; 4] = [INK, GREEN, ORANGE, RED];

fn main() -> eframe::Result {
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
            Ok(Box::new(Studio { batch, filter: 0, query: String::new(), page: 0, threshold: 300 }))
        }),
    )
}

struct Studio {
    batch: Batch,
    filter: usize,
    query: String,
    page: usize,
    threshold: u32,
}

fn warning(p: &trimbox::Page, limit: u32) -> String {
    let mut notes = Vec::new();
    if p.size_source != "TrimBox" {
        notes.push("Нет TrimBox");
    }
    if p.bleed_mm.is_none_or(|b| b.iter().any(|&v| v <= 0.)) {
        notes.push("Проверить вылеты");
    }
    if let Ok(art) = &p.artwork {
        if art.ppi.is_some_and(|(lo, _)| lo.round() < limit as f64) {
            notes.push("Низкий PPI");
        }
        if art.live_text {
            notes.push("Живой текст");
        }
    }
    notes.join(" · ")
}

fn missing_profile(report: &trimbox::Report) -> bool {
    report.profiles.is_empty()
        || report
            .profiles
            .iter()
            .any(|v| v.starts_with("нет встроенного") || v.starts_with("ICC не распознан"))
}

fn status(file: &File, limit: u32) -> usize {
    match &file.scan {
        None => 0,
        Some(Err(_)) => 3,
        Some(Ok(r)) if r.pages.iter().any(|p| p.artwork.is_err()) => 3,
        Some(Ok(r))
            if missing_profile(r) || r.pages.iter().any(|p| !warning(p, limit).is_empty()) =>
        {
            2
        }
        _ => 1,
    }
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let old = self.batch.files.len();
        self.batch.update(ctx);
        CentralPanel::default().frame(Frame::NONE.fill(WHITE)).show(ctx, |ui| {
            let (w, h) = (ui.available_width(), ui.available_height());
            self.sidebar(ui, h);
            if self.batch.files.len() > old {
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
                    "Отпустите PDF для проверки",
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
            "Добавить PDF",
            "Выбрать файлы  ·  Ctrl+O",
            true,
        ) {
            b.pick();
        }
        if action(
            ui,
            rect(14., 121., SIDE - 28., 35.),
            "folder",
            "Открыть папку",
            "Добавить PDF из папки без подпапок",
            true,
        ) {
            b.folder();
        }
        mono(&p, 20., 195., "ФИЛЬТРЫ", 12., MUTED);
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
        mono(&p, 20., 401., "ПОРОГ ПРОВЕРКИ", 12., MUTED);
        text(&p, 20., 437., "Мин. PPI", 14., INK);
        let r = rect(122., 421., 68., 32.);
        p.rect_filled(r, 5, WHITE);
        border(&p, r, 5, LINE);
        ui.put(
            r.shrink(2.),
            DragValue::new(&mut self.threshold)
                .range(1..=2400)
                .speed(1.)
                .update_while_editing(false),
        )
        .on_hover_text("Нажмите для ввода или потяните в сторону");
        if action(
            ui,
            rect(14., h - 57., SIDE - 28., 34.),
            "bin",
            "Очистить список",
            "Файлы на диске останутся",
            !b.files.is_empty(),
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
        mono(&p, x, 29., "Проверка", 13., MUTED);
        icon(&p, pos2(x + 83., 29.), "right", MUTED);
        mono(&p, x + 105., 29., FILTERS[self.filter], 13., INK);
        let b = &mut self.batch;
        let ready = !b.files.is_empty() && b.done() == b.files.len();
        if action(
            ui,
            rect(w - 296., 13., 118., 32.),
            "refresh",
            "Обновить",
            "Проверить все PDF заново",
            ready,
        ) {
            b.refresh();
            self.page = 0;
        }
        if action(
            ui,
            rect(w - 170., 13., 146., 32.),
            "copy",
            "Копировать",
            "Скопировать всю таблицу для Excel",
            ready,
        ) {
            b.copy(ui.ctx());
        }
        fit(&p, x + 240., 29., w - 310. - x - 240., &b.message, FontId::proportional(13.), MUTED);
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
        for (offset, label, size, color) in [
            (-8., "Перетащите PDF сюда", 25., INK),
            (28., "Выберите один или несколько макетов для проверки", 15., MUTED),
        ] {
            p.text(
                pos2(x, y + offset),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(size),
                color,
            );
        }
        if action(
            ui,
            rect(x - 91., 65. + y, 182., 38.),
            "add",
            "Выбрать файлы",
            "Открыть PDF  ·  Ctrl+O",
            true,
        ) {
            self.batch.pick();
        }
        p.text(
            pos2(x, r.bottom() - 29.),
            Align2::CENTER_CENTER,
            "Обработка на компьютере  ·  Оригиналы не изменяются",
            FontId::monospace(12.),
            MUTED,
        );
    }
    fn results(&mut self, ui: &mut Ui, w: f32, h: f32) {
        let p = ui.painter().clone();
        let x = SIDE + 24.;
        let right = w - 24.;
        let b = &mut self.batch;
        text(&p, x, 102., "Макеты", 26., INK);
        mono(
            &p,
            x + 120.,
            104.,
            &format!("{} / {} проверено", b.done(), b.files.len()),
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
            .hint_text("Найти по имени")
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
        for (i, f) in b.files.iter().enumerate() {
            let name = f.name();
            let state = status(f, self.threshold);
            if (self.filter == 0 || self.filter == state) && name.to_lowercase().contains(&query) {
                for (j, cells) in f.rows().into_iter().enumerate() {
                    let page_state = match &f.scan {
                        Some(Ok(r)) if r.pages[j].artwork.is_err() => 3,
                        Some(Ok(r))
                            if missing_profile(r)
                                || !warning(&r.pages[j], self.threshold).is_empty() =>
                        {
                            2
                        }
                        Some(Ok(_)) => 1,
                        _ => state,
                    };
                    rows.push((i, j, page_state, cells));
                }
            }
        }
        if rows.is_empty() {
            let msg = if b.done() < b.files.len() {
                "Проверка…"
            } else {
                "По этому фильтру файлов нет"
            };
            text(&p, x, 181., msg, 17., MUTED);
            if ui.put(rect(x, 207., 165., 33.), Button::new("Сбросить фильтры")).clicked()
            {
                self.filter = 0;
                self.query.clear();
            }
            return;
        }
        if !rows.iter().any(|r| (r.0, r.1) == (b.selected, self.page)) {
            b.selected = rows[0].0;
            self.page = rows[0].1;
        }
        let width = right - x;
        let y = h - 210.;
        let top = rect(x, 143., width, 36.);
        p.rect_filled(top, CornerRadius { nw: 7, ne: 7, ..Default::default() }, GREY);
        let widths = [0.30, 0.135, 0.113, 0.218, 0.104, 0.130];
        let mut xs = [x; 7];
        for i in 0..6 {
            xs[i + 1] = xs[i] + width * widths[i];
        }
        for (i, t) in
            ["ФАЙЛ", "РАЗМЕР, ММ", "ВЫЛЕТ, ММ", "ПРОФИЛЬ", "PPI", "ЖИВОЙ ТЕКСТ"].iter().enumerate()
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
                .show_rows(ui, 46., rows.len(), |ui, range| {
                    for n in range {
                        let (i, j, state, cells) = &rows[n];
                        let file = &b.files[*i];
                        let (r, resp) = ui.allocate_exact_size(vec2(width, 46.), Sense::click());
                        if resp.clicked() {
                            b.selected = *i;
                            self.page = *j;
                        }
                        let row = ui.painter();
                        let mid = r.center().y;
                        let chosen = (b.selected, self.page) == (*i, *j);
                        if chosen {
                            row.rect_filled(r, 0, Color32::from_rgb(255, 247, 240));
                            row.rect_filled(rect(x, r.top(), 3., r.height()), 0, ORANGE);
                        } else if resp.hovered() || resp.has_focus() {
                            row.rect_filled(r, 0, GREY);
                        }
                        line(row, r.left_top(), r.right_top(), LINE);
                        row.circle_filled(
                            pos2(x + 16., mid),
                            3.7,
                            if *state == 0 { MUTED } else { COLORS[*state] },
                        );
                        let multi = matches!(&file.scan,Some(Ok(r)) if r.pages.len()>1);
                        let name = file.name();
                        let name = if multi { format!("{}  ·  {}", j + 1, name) } else { name };
                        fit(
                            row,
                            x + 30.,
                            mid,
                            xs[1] - x - 31.,
                            &name,
                            FontId::proportional(14.),
                            INK,
                        );
                        if let Some(Ok(report)) = &file.scan {
                            let page = &report.pages[*j];
                            let [w, h] = page.size_mm;
                            let mut size = format!("{}×{}", mm(w), mm(h));
                            if page.size_source != "TrimBox" {
                                size.push('*');
                            }
                            let bleed = if cells[2].contains('/') {
                                "Разные"
                            } else if page.bleed_mm.is_none() {
                                "—"
                            } else {
                                &cells[2]
                            };
                            let profile = cells[3].trim_end_matches(" (Custom)");
                            let ppi =
                                if cells[4] == "Нет растра" { "—" } else { &cells[4] };
                            let low = page.artwork.as_ref().is_ok_and(|a| {
                                a.ppi.is_some_and(|(lo, _)| lo.round() < self.threshold as f64)
                            });
                            for (k, value) in
                                [size.as_str(), bleed, profile, ppi, &cells[5]].iter().enumerate()
                            {
                                let l = xs[k + 1] + 10.;
                                let color = if (k == 3 && low) || (k == 4 && cells[5] == "Есть")
                                {
                                    ORANGE
                                } else {
                                    INK
                                };
                                let font = if k == 2 {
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
                                COLORS[*state],
                            );
                        }
                        resp.on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(file.path.display().to_string());
                    }
                });
        });
        border(&p, rect(x, 143., width, y - 143.), 7, LINE);
        let f = &b.files[b.selected];
        let cells = &rows.iter().find(|r| (r.0, r.1) == (b.selected, self.page)).unwrap().3;
        let detail = rect(x, y + 17., width, 174.);
        border(&p, detail, 9, LINE);
        let mid = y + 44.;
        paper(&p, rect(x + 19., mid - 15., 24., 30.));
        fit(&p, x + 56., mid, width - 245., &f.name(), FontId::proportional(17.), INK);
        if action(
            ui,
            rect(right - 150., mid - 15., 135., 30.),
            "close",
            "Убрать файл",
            "Удалить из списка, сохранив оригинал",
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
        let factor = (102. / a).min(63. / d);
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
        ui.interact(rect(x, sy, 170., 118.), Id::new("diagram"), Sense::hover())
            .on_hover_text("Схема условная. Оранжевый контур — BleedBox.");
        let split = x + width * 0.55;
        line(&p, pos2(split, sy + 14.), pos2(split, sy + 105.), LINE);
        let mut warnings = warning(page, self.threshold);
        if missing_profile(report) {
            if !warnings.is_empty() {
                warnings.push_str(" · ");
            }
            warnings.push_str("Проверить ICC");
        }
        let (note, accent) = match &page.artwork {
            Err(e) => (format!("Ошибка — {e}"), RED),
            _ if warnings.is_empty() => ("Без замечаний".into(), GREEN),
            _ => (warnings, ORANGE),
        };
        let data = [
            (
                x + 174.,
                split,
                "Страница",
                format!("{} / {}   ·   {}", self.page + 1, report.pages.len(), page.size_source),
                INK,
            ),
            (x + 174., split, "Формат", format!("{} × {} мм", mm(a), mm(d)), INK),
            (
                x + 174.,
                split,
                "Вылеты",
                if page.bleed_mm.is_some() {
                    format!("{} мм", cells[2])
                } else {
                    cells[2].clone()
                },
                INK,
            ),
            (split + 20., right, "Профиль", cells[3].clone(), INK),
            (
                split + 20.,
                right,
                "Растр",
                if cells[4] == "Нет растра" {
                    cells[4].clone()
                } else {
                    format!("{} PPI", cells[4])
                },
                INK,
            ),
            (split + 20., right, "Проверка", note, accent),
        ];
        for (i, (l, end, key, val, c)) in data.iter().enumerate() {
            let cy = sy + 30. + (i % 3) as f32 * 30.;
            text(&p, *l, cy, key, 14., MUTED);
            fit(&p, l + 82., cy, end - l - 91., val, FontId::monospace(13.), *c);
            let tooltip = if i == 2 {
                format!("{} · слева / сверху / справа / снизу", val)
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
    }
}
