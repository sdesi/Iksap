use crate::{batch::File, theme::*};
use crate::batch::Document;
use eframe::egui::*;
use std::io::{self, Write};
use iksap::{Page, Report};

pub fn missing_profile(report: &Report) -> bool {
    report.profiles.is_empty()
        || report
            .profiles
            .iter()
            .any(|v| v.starts_with("No embedded") || v.starts_with("Unrecognized ICC"))
}

const WARN: usize = 2;
const ERROR: usize = 3;

// The same rules drive the sidebar, document dots, page badges and detail view.
fn evaluate(report: &Report, p: &Page, limit: u32, mut emit: impl FnMut(usize, &'static str)) {
    if p.size_mm.contains(&0.) {
        emit(ERROR, "Zero page size");
    }
    if p.size_source != "TrimBox" {
        emit(WARN, "No TrimBox — trim size unknown");
    } else {
        match p.bleed_mm {
            None => emit(WARN, "No BleedBox — bleed unknown"),
            Some(b) if b.iter().any(|&v| v < 0.) => emit(ERROR, "BleedBox cuts into TrimBox"),
            Some(b) if b.contains(&0.) => emit(WARN, "Zero bleed"),
            _ => {}
        }
    }
    if let [a, b] = report.pages.as_slice() {
        if a.size_source == "TrimBox"
            && b.size_source == "TrimBox"
            && a.size_mm.iter().zip(b.size_mm).any(|(x, y)| (x - y).abs() > 0.1)
        {
            emit(WARN, "Trim sizes differ between pages");
        }
    }
    if missing_profile(report) {
        emit(WARN, "No readable ICC profile");
    }
    let Ok(a) = &p.artwork else {
        emit(ERROR, "Page analysis failed");
        return;
    };
    let c = &a.checks;
    if !c.missing_fonts.is_empty() {
        emit(ERROR, "Unembedded fonts");
    }
    if c.white_overprint {
        emit(ERROR, "White CMYK overprint");
    }
    if c.unknown_font {
        emit(WARN, "Could not verify font");
    }
    if c.incomplete {
        emit(WARN, "Some object properties are unknown");
    }
    if !c.painted {
        emit(WARN, "Possibly blank page");
    }
    if c.colors.contains("RGB") {
        emit(WARN, "RGB objects");
    }
    if c.rich_black_text {
        emit(WARN, "Rich black text");
    }
    if c.max_cmyk.is_some_and(|v| v > 300.0001) {
        emit(WARN, "Total CMYK exceeds 300%");
    }
    if c.min_line_mm.is_some_and(|v| v < 0.1 - 1e-7) {
        emit(WARN, "Lines thinner than 0.1 mm");
    }
    if a.ppi.is_some_and(|(lo, _)| lo.round() < limit as f64) {
        emit(WARN, "Low PPI");
    }
    if a.live_text {
        emit(WARN, "Live text");
    }
}

pub fn page_state(report: &Report, p: &Page, limit: u32) -> usize {
    let mut state = 1;
    evaluate(report, p, limit, |level, _| state = state.max(level));
    state
}

pub fn status(file: &File, limit: u32) -> usize {
    match &file.scan {
        None => 0,
        Some(Err(_)) => ERROR,
        Some(Ok(Document::Pdf(r,_))) => r.pages.iter().map(|p| page_state(r, p, limit)).max().unwrap_or(ERROR),
        Some(Ok(Document::Design(d))) => if d.notice.is_empty() { 0 } else { WARN },
        Some(Ok(Document::Raster(image))) => image.state(limit),
    }
}

// Ограничиваем подсказку, но ищем ошибки по всему документу, включая последнюю страницу.
pub fn quick_note(file: &File, limit: u32) -> String {
    let report = match &file.scan {
        Some(Ok(Document::Pdf(r,_))) if !r.pages.is_empty() => r,
        Some(Ok(Document::Design(d))) => return d.notice.clone(),
        Some(Ok(Document::Raster(image))) => return image.summary(limit),
        Some(Ok(_)) => return "Empty PDF".into(),
        Some(Err(e)) => {
            return format!("PDF preflight failed · {}", e.chars().take(140).collect::<String>());
        }
        None => return "Queued".into(),
    };
    pdf_summary(report,limit).1
}

pub fn quick_check(path: &std::path::Path, limit: u32) -> String {
    let (state,note) = match iksap::inspect_for_explorer(path) {
        Ok(report) => pdf_summary(&report,limit),
        Err(e) => (ERROR,format!("PDF preflight failed · {}",e.to_string().chars().take(140).collect::<String>())),
    };
    format!("{state}\n{note}")
}

fn pdf_summary(report: &Report, limit: u32) -> (usize,String) {
    let mut lines = vec![format!("Pages · {}     Min. PPI · {limit}", report.pages.len())];
    let mut count = 0;
    let mut state = 1;
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    for (i, page) in report.pages.iter().enumerate() {
        evaluate(report, page, limit, |level, note| {
            count += 1;
            state = state.max(level);
            let list = if level == ERROR { &mut errors } else { &mut warnings };
            if list.len() < 5 { list.push((i+1, note)); }
        });
    }
    lines.extend(errors.into_iter().chain(warnings).take(5).map(|(i, note)| format!("Page {i} · {note}")));
    if count == 0 {
        lines.push("Passed".into());
    } else if count > 5 {
        lines.push(format!("More findings · {}", count - 5));
    }
    (state,lines.join("\n"))
}

fn notes(report: &Report, p: &Page, limit: u32) -> Vec<(usize, &'static str)> {
    let mut issues = Vec::new();
    evaluate(report, p, limit, |level, text| issues.push((level, text)));
    issues.sort_by_key(|(level, _)| std::cmp::Reverse(*level));
    issues
}

pub fn summary(report: &Report, page: usize, limit: u32) -> (String, usize) {
    let mut at = page;
    let mut worst = page_state(report, &report.pages[page], limit);
    for (i, p) in report.pages.iter().enumerate() {
        if worst == ERROR {
            break;
        }
        let level = page_state(report, p, limit);
        if level > worst {
            at = i;
            worst = level;
        }
    }
    let issues = notes(report, &report.pages[at], limit);
    let prefix = if at != page { format!("Page {} · ", at + 1) } else { String::new() };
    let text = issues.iter().map(|(_, v)| *v).collect::<Vec<_>>().join(" · ");
    if issues.is_empty() {
        ("Passed".into(), 1)
    } else {
        (prefix + &text, worst)
    }
}

pub fn colors_and_fonts(p: &Page) -> (String, String) {
    let Ok(a) = &p.artwork else {
        return ("Unknown".into(), "Unknown".into());
    };
    let c = &a.checks;
    let colors = if c.colors.is_empty() {
        if c.incomplete {
            "Unknown".into()
        } else {
            "None detected".into()
        }
    } else {
        c.colors.iter().cloned().collect::<Vec<_>>().join(", ")
    };
    let fonts = if !c.missing_fonts.is_empty() {
        format!("Not embedded — {}", c.missing_fonts.iter().cloned().collect::<Vec<_>>().join(", "))
    } else if c.unknown_font {
        "Unknown".into()
    } else if a.live_text {
        "Embedded".into()
    } else {
        "No live text".into()
    };
    (colors, fonts)
}

// Один набор подписей и значений для «Всех проверок» и просмотра по пробелу.
pub fn values(report: &Report, p: &Page, cells: &[String; 6], limit: u32) -> Vec<(&'static str, String, usize)> {
    let mut fields = Vec::new();
    let mut row = |label, value: String, level| {
        fields.push((label, value, level));
    };
    let warn = |condition| if condition { WARN } else { 0 };
    row("Size, mm", cells[1].clone(), warn(p.size_source != "TrimBox"));
    let bleed_label = if cells[2].contains(" / ") { "Bleed, mm · L / T / R / B" } else { "Bleed, mm" };
    row(bleed_label, cells[2].clone(), 0);
    row("ICC profile", cells[3].clone(), warn(missing_profile(report)));
    let low = p.artwork.as_ref().is_ok_and(|a| a.ppi.is_some_and(|(lo, _)| lo.round() < limit as f64));
    row("Image PPI", cells[4].clone(), warn(low));
    row("Live text", cells[5].clone(), warn(p.artwork.as_ref().is_ok_and(|a| a.live_text)));
    if let Ok(a) = &p.artwork {
        let c = &a.checks;
        let (colors, fonts) = colors_and_fonts(p);
        let found = |v| {
            if v { "Yes" } else if c.incomplete { "Incomplete data" } else { "None detected" }
        };
        row("Object colors", colors, warn(c.colors.contains("RGB")));
        row("Fonts", fonts, if c.missing_fonts.is_empty() { warn(c.unknown_font) } else { ERROR });
        row("Rich black text", found(c.rich_black_text).into(), warn(c.rich_black_text));
        row("Overprint", found(c.overprint).into(), 0);
        row("White overprint", found(c.white_overprint).into(), if c.white_overprint { ERROR } else { 0 });
        row("Transparency", found(c.transparency).into(), 0);
        row("Max. CMYK", c.max_cmyk.map_or_else(|| "No data".into(), |v| format!("{v:.1}%")), 0);
        let line = c.min_line_mm.map_or_else(|| "No data".into(), |v| {
            if v == 0. { "Hairline".into() } else { format!("{v:.3} mm") }
        });
        row("Min. line width", line, warn(c.min_line_mm.is_some_and(|v| v < 0.1-1e-7)));
    }
    fields
}

// Построчный UTF-8 по stdout. Имена шрифтов и профилей могут содержать разделители.
pub fn write_preview(mut out: impl Write, file: &File, limit: u32) -> io::Result<()> {
    let clean = |s: &str| s.replace(['\n', '\r', '\t', '\0'], " ");
    writeln!(out, "{}", status(file, limit))?;
    let Some(report) = file.pdf() else {
        writeln!(out, "Error\t{}", clean(&quick_note(file, limit)))?;
        return out.flush();
    };
    for (p, cells) in report.pages.iter().zip(File::checked_rows(report)) {
        let issues = notes(report, p, limit);
        let [width, height] = p.size_mm.map(crate::batch::mm);
        writeln!(out, "Page\t{}\t{}\t{width}\t{height}", issues.first().map_or(1, |x| x.0), p.size_source)?;
        for area in &p.boxes {
            let [l, t, r, b] = area.edges;
            writeln!(out, "Box\t{}\t{l}\t{t}\t{r}\t{b}", area.name)?;
        }
        for (label, value, level) in values(report, p, &cells, limit).into_iter().skip(1) {
            writeln!(out, "{level}\t{label}\t{}", clean(&value))?;
        }
        for (level, msg) in issues {
            writeln!(out, "{level}\t{msg}")?;
        }
        if let Err(e) = &p.artwork {
            writeln!(out, "{ERROR}\t{}", clean(&e.to_string()))?;
        }
    }
    writeln!(out, "End\t{}", report.pages.len())?;
    out.flush()
}

fn ink_names(checks: &iksap::Checks) -> (String, String) {
    let mut inks = std::collections::BTreeSet::new();
    let mut spaces = std::collections::BTreeSet::new();
    for space in &checks.colors {
        if let Some((kind, names)) = space.split_once(" · ") {
            let count = if kind == "DeviceN" { usize::MAX } else { 1 };
            for name in names.splitn(count, ", ") {
                match name {
                    "Cyan" | "Magenta" | "Yellow" | "Black" => {
                        spaces.insert("CMYK");
                    }
                    "All" => {
                        spaces.insert("Registration");
                    }
                    "None" => (),
                    _ => {
                        inks.insert(name);
                        spaces.insert("Spot");
                    }
                }
            }
        } else {
            spaces.insert(space.as_str());
        }
    }
    let names = if inks.is_empty() {
        if checks.incomplete { "Unknown".into() } else { "None".into() }
    } else {
        inks.into_iter().collect::<Vec<_>>().join(", ")
    };
    (spaces.into_iter().collect::<Vec<_>>().join(", "), names)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Highlight {
    Bounds, Bleed, Objects(&'static str, u32),
}

fn locate(key: &str, page: &Page, limit: u32) -> Option<Highlight> {
    use Highlight::*;
    let a = page.artwork.as_ref().ok()?;
    let c = &a.checks;
    Some(match key {
        "Size basis" => Bounds,
        "Bleed" if page.bleed_mm.is_some() => Bleed,
        "Images" if a.images > 0 => Objects("images", 0),
        "Image PPI" | "Images · PPI" if a.ppi.is_some() => {
            if a.ppi?.0.round() < limit as f64 { Objects("low", limit) } else { Objects("images", 0) }
        }
        "Min. line" if c.min_line_mm? < 0.1 - 1e-7 => Objects("thin", 0),
        "Min. line" if c.min_line_mm.is_some() => Objects("line", (c.min_line_mm? * 100000.).round() as u32),
        "Objects" if c.colors.contains("RGB") => Objects("rgb", 0),
        "Spot inks" if !matches!(ink_names(c).1.as_str(), "None" | "Unknown") => Objects("spot", 0),
        "Live text" if a.live_text => Objects("text", 0),
        "Fonts" if a.live_text && !c.unknown_font => Objects("text", 0),
        "Missing fonts" if !c.missing_fonts.is_empty() => Objects("fonts", 0),
        "Rich black" if c.rich_black_text => Objects("rich", 0),
        "Overprint" if c.overprint => Objects("overprint", 0),
        "White OP" if c.white_overprint => Objects("white", 0),
        "Transparency" if c.transparency => Objects("alpha", 0),
        "Max. CMYK" if c.max_cmyk.is_some() => Objects("ink", (c.max_cmyk? * 1000.).round() as u32),
        _ => return None,
    })
}

const COLUMN_GAP: f32 = 20.;
const ROW_HEIGHT: f32 = 19.;
const HEADER_HEIGHT: f32 = 18.;

type Column = (&'static str, &'static [&'static str]);

fn groups(width: f32) -> &'static [Column] {
    if width >= 835. {
        &[
            ("Page", &["Size basis", "Bleed", "Min. line"]),
            ("Images & ink", &["Images", "Image PPI", "Max. CMYK"]),
            ("Color", &["ICC profile", "Objects", "Spot inks"]),
            ("Text", &["Live text", "Fonts", "Rich black"]),
            ("Print", &["Transparency", "Overprint", "White OP"]),
        ]
    } else if width >= 675. {
        &[
            ("Page & images", &["Size basis", "Bleed", "Images", "Image PPI"]),
            ("Color", &["ICC profile", "Objects", "Spot inks", "Max. CMYK"]),
            ("Text", &["Live text", "Fonts", "Rich black"]),
            ("Print", &["Min. line", "Transparency", "Overprint", "White OP"]),
        ]
    } else if width >= 520. {
        &[
            ("Page & images", &["Size basis", "Bleed", "Images", "Image PPI", "Min. line"]),
            ("Color", &["ICC profile", "Objects", "Spot inks", "Max. CMYK", "Transparency"]),
            ("Text & print", &["Live text", "Fonts", "Rich black", "Overprint", "White OP"]),
        ]
    } else {
        &[
            ("Page & print", &["Size basis", "Bleed", "Images · PPI", "Min. line", "Transparency", "Overprint", "White OP"]),
            ("Color & text", &["ICC profile", "Objects", "Spot inks", "Max. CMYK", "Live text", "Fonts", "Rich black"]),
        ]
    }
}

// Use the full pane width. When space is tight, shrink the longest values first.
fn fit_columns(widths: &mut [f32], available: f32) {
    let gaps = COLUMN_GAP * (widths.len() - 1) as f32;
    let mut remaining = available - gaps;
    let spare = (remaining - widths.iter().sum::<f32>()) / widths.len() as f32;
    if spare >= 0. {
        for width in widths {
            *width += spare;
        }
        return;
    }
    let mut order = [0, 1, 2, 3, 4];
    let order = &mut order[..widths.len()];
    order.sort_unstable_by(|&a, &b| widths[a].total_cmp(&widths[b]));
    for (i, &col) in order.iter().enumerate() {
        let share = remaining / (widths.len() - i) as f32;
        widths[col] = widths[col].min(share);
        remaining -= widths[col];
    }
}

pub fn panel_height(width: f32) -> f32 {
    let rows = groups(width).iter().map(|(_, keys)| keys.len()).max().unwrap_or(0);
    HEADER_HEIGHT + ROW_HEIGHT * rows as f32
}

// The same checks as the export, arranged to keep all production values in view.
pub fn columns(
    ui: &mut Ui,
    area: Rect,
    path: &std::path::Path,
    report: &Report,
    index: usize,
    cells: &[String; 6],
    limit: u32,
) -> Option<Highlight> {
    let page = &report.pages[index];
    let colors = palette(ui.visuals().dark_mode);
    let p = ui.painter_at(area);
    let groups = groups(area.width());
    let Ok(art) = &page.artwork else {
        fit(
            &p,
            area.left(),
            area.top() + 14.,
            area.width(),
            &cells[4],
            FontId::proportional(14.),
            colors.status[ERROR].text,
        );
        return None;
    };

    let (mut objects, names) = ink_names(&art.checks);
    let mut rows = vec![("Spot inks", names, 0), ("Images", art.images.to_string(), 0)];
    for (label, mut value, mut level) in values(report, page, cells, limit) {
        let label = match label {
            "Size, mm" => {
                value = page.size_source.into();
                "Size basis"
            }
            l if l.starts_with("Bleed") => {
                if let Some(b) = page.bleed_mm {
                    value.push_str(" mm");
                    if b.iter().any(|v| *v < 0.) {
                        level = ERROR
                    } else if b.contains(&0.) {
                        level = WARN
                    }
                } else if page.size_source == "TrimBox" {
                    level = WARN
                }
                "Bleed"
            }
            "Image PPI" if groups.len() == 2 => {
                if art.images > 0 {
                    value = format!("{} · {value}", art.images);
                }
                "Images · PPI"
            }
            "Object colors" => {
                if !objects.is_empty() {
                    value = std::mem::take(&mut objects);
                }
                "Objects"
            }
            "Max. CMYK" => {
                if art.checks.max_cmyk.is_some_and(|v| v > 300.0001) {
                    level = WARN
                }
                "Max. CMYK"
            }
            "Fonts" if level == ERROR => {
                value = art.checks.missing_fonts.iter().cloned().collect::<Vec<_>>().join(", ");
                "Missing fonts"
            }
            "Min. line width" => "Min. line",
            "Rich black text" => "Rich black",
            "White overprint" => "White OP",
            l => l,
        };
        if value == "None detected" {
            value = "No".into();
        }
        if value == "Incomplete data" {
            value = "Unknown".into();
        }
        rows.push((label, value, level));
    }
    let mut widths = [124.0_f32; 5];
    let widths = &mut widths[..groups.len()];
    let mut fields = Vec::with_capacity(rows.len());
    for (key, value, level) in &rows {
        let slot = if *key == "Missing fonts" { "Fonts" } else { *key };
        let Some(col) = groups.iter().position(|(_, labels)| labels.contains(&slot)) else {
            continue;
        };
        let label = p.layout_no_wrap(key.to_string(), FontId::proportional(12.), colors.muted);
        let tone = if *level == ERROR { colors.status[ERROR] } else { colors.warning };
        let ink = if *level > 1 { tone.text } else { colors.ink };
        let font = if *key == "ICC profile" { FontId::proportional(12.) } else { FontId::monospace(12.) };
        let val = fitted_text(&p, area.width(), value, font.clone(), ink);
        widths[col] = widths[col].max((label.size().x + 15. + val.size().x).ceil());
        fields.push((slot, *key, value, *level, label, val, font, ink, tone));
    }
    fit_columns(widths, area.width());
    let mut x = area.left();
    let mut highlight = None;
    for ((title, labels), &width) in groups.iter().zip(widths.iter()) {
        let y = area.top();
        text(&p, x, y + 8., title, 13., colors.ink);
        for (i, slot) in labels.iter().enumerate() {
            let Some((_, key, value, level, label, val, font, ink, tone)) = fields.iter().find(|r| r.0 == *slot) else {
                continue;
            };
            let bounds = rect(x, y + HEADER_HEIGHT + ROW_HEIGHT * i as f32, width, ROW_HEIGHT);
            let item = ui.interact(bounds, ui.id().with(("property", path, index, key)), Sense::hover());
            let center = bounds.center().y;
            let warn = *level > 1;
            let room = width - label.size().x - 15.;
            let val = if val.size().x > room {
                fitted_text(&p, room, value, font.clone(), *ink)
            } else {
                val.clone()
            };
            let at = pos2(x + label.size().x + 11., center - val.size().y * 0.5);
            let target = item.hovered().then(|| locate(key, page, limit)).flatten();
            if target.is_some() {
                highlight = target;
                p.rect_filled(bounds.expand2(vec2(3., -1.)), 3, colors.grey);
            }
            if warn {
                let chip = rect(at.x - 4., center - 9., val.size().x + 8., 18.);
                tone.badge(&p, chip, 5, if item.hovered() { 0.86 } else { 0.48 });
            }
            p.galley(pos2(x, center - label.size().y * 0.5), label.clone(), colors.muted);
            p.galley(at, val, *ink);
        }
        x += width + COLUMN_GAP;
    }
    highlight
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_width_columns_reduce_height_without_losing_checks() {
        let keys = |w| {
            let mut keys = std::collections::BTreeSet::new();
            for (_, labels) in groups(w) {
                for &label in *labels {
                    if label == "Images · PPI" {
                        assert!(keys.insert("Images") && keys.insert("Image PPI"));
                    } else {
                        assert!(keys.insert(label));
                    }
                }
            }
            keys
        };
        for (w, n, h) in [(460., 2, 151.), (600., 3, 113.), (720., 4, 94.), (960., 5, 75.)] {
            assert_eq!(groups(w).len(), n);
            assert_eq!(panel_height(w), h);
            assert_eq!(keys(w), keys(600.));
            for longest in [150., 600.] {
                let mut widths = vec![124.; n];
                widths[1] = longest;
                fit_columns(&mut widths, w);
                let total = widths.iter().sum::<f32>() + (n - 1) as f32 * COLUMN_GAP;
                assert!((total - w).abs() < 0.01);
            }
        }
    }

    #[test]
    fn named_plates_exclude_process_and_registration_channels() {
        let mut checks = iksap::Checks::default();
        checks.colors.extend(["DeviceN · Cyan, Varnish, PANTONE 186 C", "Spot · Varnish",
            "Spot · All", "Spot · None"].map(String::from));
        let (spaces, names) = ink_names(&checks);
        assert_eq!(names, "PANTONE 186 C, Varnish");
        assert_eq!(spaces, "CMYK, Registration, Spot");
    }

    fn clean_page() -> Page {
        let mut art = iksap::Artwork::default();
        art.checks.painted = true;
        art.checks.colors.insert("CMYK".into());
        Page {
            size_mm: [90., 50.],
            size_source: "TrimBox",
            boxes: Vec::new(),
            bleed_mm: Some([3.; 4]),
            artwork: Ok(art),
        }
    }

    #[test]
    fn hidden_findings_affect_the_whole_document() {
        let mut r =
            Report { profiles: vec!["ICC".into()], pages: vec![clean_page(), clean_page()] };
        assert_eq!(page_state(&r, &r.pages[1], 300), 1);
        r.pages[1].bleed_mm = Some([3., 3., 0., 3.]);
        assert_eq!(page_state(&r, &r.pages[1], 300), WARN);
        r.pages[1].bleed_mm = Some([3., 3., -0.5, 3.]);
        assert_eq!(page_state(&r, &r.pages[0], 300), 1);
        let (msg, color) = summary(&r, 0, 300);
        assert!(msg.contains("Page 2") && msg.contains("BleedBox"));
        assert_eq!(color, ERROR);
        let file = File { path: "test.pdf".into(), scan: Some(Ok(Document::Pdf(r,Default::default()))) };
        assert_eq!(status(&file, 300), ERROR);
    }

    #[test]
    fn preview_keeps_untrusted_text_in_one_field_and_reports_failed_page() {
        let mut bad = clean_page();
        bad.artwork = Err("unreadable\nPage\t1".into());
        let r = Report { profiles: vec!["Profile\r\nEnd\t1".into()], pages: vec![clean_page(), bad] };
        let file = File { path: "test.pdf".into(), scan: Some(Ok(Document::Pdf(r,Default::default()))) };
        let mut out = Vec::new();
        write_preview(&mut out, &file, 300).unwrap();
        let result = String::from_utf8(out).unwrap();
        assert!(result.starts_with("3\nPage\t1\tTrimBox\t90\t50\n"));
        assert!(result.contains("ICC profile\tProfile  End 1\n"));
        assert!(result.ends_with("3\tunreadable Page 1\nEnd\t2\n"));
        assert_eq!(result.lines().filter(|s| s.starts_with("Page\t")).count(), 2);
    }

    #[test]
    fn quick_check_keeps_last_page_error_and_current_ppi_limit() {
        let mut pages: Vec<_> = (0..8).map(|_| clean_page()).collect();
        for page in &mut pages {
            page.artwork.as_mut().unwrap().ppi = Some((250., 300.));
        }
        let r = Report { profiles: vec!["ICC".into()], pages };
        let mut file = File { path: "test.pdf".into(), scan: Some(Ok(Document::Pdf(r,Default::default()))) };
        assert_eq!(status(&file, 250), 1);
        assert!(quick_note(&file, 250).contains("Passed"));
        assert_eq!(status(&file, 251), WARN);
        assert!(quick_note(&file, 251).contains("More findings · 3"));
        let Some(Ok(Document::Pdf(r,_))) = &mut file.scan else { unreachable!() };
        r.pages[7].bleed_mm = Some([3., 3., -1., 3.]);
        assert_eq!(status(&file, 251), ERROR);
        let note = quick_note(&file, 251);
        assert!(note.lines().nth(1).unwrap().starts_with("Page 8 · BleedBox"));
        file.scan = Some(Err("Password required".into()));
        assert_eq!(status(&file, 250), ERROR);
        assert!(quick_note(&file, 250).contains("Password required"));
    }

    #[test]
    fn boundaries_and_informational_checks() {
        let r = Report { profiles: vec!["ICC".into()], pages: vec![clean_page()] };
        let mut p = clean_page();
        let c = &mut p.artwork.as_mut().unwrap().checks;
        c.min_line_mm = Some(0.1);
        c.max_cmyk = Some(300.);
        c.colors.insert("Spot · Gold".into());
        c.transparency = true;
        assert_eq!(page_state(&r, &p, 300), 1);
        p.artwork.as_mut().unwrap().checks.max_cmyk = Some(301.);
        assert_eq!(page_state(&r, &p, 300), WARN);
        let c = &mut p.artwork.as_mut().unwrap().checks;
        c.max_cmyk = None;
        c.min_line_mm = Some(0.);
        assert_eq!(page_state(&r, &p, 300), WARN);
        p.artwork = Err("unreadable".into());
        assert_eq!(page_state(&r, &p, 300), ERROR);
    }
}
