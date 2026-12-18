use crate::{COLORS, batch::File, theme::*};
use eframe::egui::*;
use std::io::{self, Write};
use trimbox::{Page, Report};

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
        Some(Ok(r)) => r.pages.iter().map(|p| page_state(r, p, limit)).max().unwrap_or(ERROR),
    }
}

// Ограничиваем подсказку, но ищем ошибки по всему документу, включая последнюю страницу.
pub fn quick_note(file: &File, limit: u32) -> String {
    let report = match &file.scan {
        Some(Ok(r)) if !r.pages.is_empty() => r,
        Some(Ok(_)) => return "Empty PDF".into(),
        Some(Err(e)) => {
            return format!("PDF preflight failed · {}", e.chars().take(140).collect::<String>());
        }
        None => return "Queued".into(),
    };
    let mut lines = vec![format!("Pages · {}     Min. PPI · {limit}", report.pages.len())];
    let mut count = 0;
    for level in [ERROR, WARN] {
        for (i, p) in report.pages.iter().enumerate() {
            evaluate(report, p, limit, |severity, note| {
                if severity == level {
                    if count < 5 {
                        lines.push(format!("Page {} · {note}", i + 1));
                    }
                    count += 1;
                }
            });
        }
    }
    if count == 0 {
        lines.push("Passed".into());
    } else if count > 5 {
        lines.push(format!("More findings · {}", count - 5));
    }
    lines.join("\n")
}

fn notes(report: &Report, p: &Page, limit: u32) -> Vec<(usize, &'static str)> {
    let mut issues = Vec::new();
    evaluate(report, p, limit, |level, text| issues.push((level, text)));
    issues.sort_by_key(|(level, _)| std::cmp::Reverse(*level));
    issues
}

pub fn summary(report: &Report, page: usize, limit: u32) -> (String, Color32) {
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
        ("Passed".into(), GREEN)
    } else {
        (prefix + &text, COLORS[worst])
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
fn values(report: &Report, p: &Page, cells: &[String; 6], limit: u32) -> Vec<(&'static str, String, usize)> {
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
        row("Min. line width", line, 0);
    }
    fields
}

// Построчный UTF-8 по stdout. Имена шрифтов и профилей могут содержать разделители.
pub fn write_preview(mut out: impl Write, file: &File, limit: u32) -> io::Result<()> {
    let clean = |s: &str| s.replace(['\n', '\r', '\t', '\0'], " ");
    writeln!(out, "{}", status(file, limit))?;
    let Some(Ok(report)) = &file.scan else {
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

pub fn details(
    ctx: &Context,
    name: &str,
    report: &Report,
    page: usize,
    cells: &[String; 6],
    limit: u32,
) -> bool {
    let p = &report.pages[page];
    let response = Modal::new(Id::new("checks"))
        .backdrop_color(Color32::from_black_alpha(65))
        .frame(Frame::new().fill(WHITE).inner_margin(22).corner_radius(12))
        .show(ctx, |ui| {
            ui.set_width(620.);
            let header = ui.allocate_space(vec2(620., 32.)).1;
            let x = header.left();
            let y = header.center().y;
            text(ui.painter(), x, y, "All checks", 21., INK);
            let close = action(ui, rect(header.right() - 34., y - 15., 34., 30.), "close", "", "Close", true);
            fit(ui.painter(), x, y+31., 610., &format!("{name}  ·  Page {} of {}", page+1, report.pages.len()),
                FontId::proportional(15.), MUTED);
            ui.add_space(29.);
            ui.separator();
            let height = (ctx.screen_rect().height()-170.).min(620.);
            ui.style_mut().spacing.scroll.floating = false;
            ui.style_mut().spacing.scroll.bar_width = 5.;
            ScrollArea::vertical().id_salt(("checks",page,name))
                .min_scrolled_height(height).max_height(height).show(ui, |ui| {
                    ui.set_width(596.);
                    ui.spacing_mut().item_spacing.y = 7.;
                    let problems = notes(report, p, limit);
                    if problems.is_empty() {
                        ui.colored_label(GREEN, "No issues found");
                    }
                    for (level, msg) in problems {
                        ui.horizontal(|ui| {
                            let dot = ui.allocate_space(vec2(8., 18.)).1.center();
                            ui.painter().circle_filled(dot, 3.5, COLORS[level]);
                            ui.label(RichText::new(msg).size(14.).color(COLORS[level]));
                        });
                    }
                    if let Err(e) = &p.artwork { ui.colored_label(RED, e.to_string()); }
                    ui.separator();
                    Grid::new("check-values").num_columns(2).spacing([14., 8.]).show(ui, |ui| {
                        let mut row = |label: &str, value: &str| {
                            ui.label(RichText::new(label).size(14.).color(MUTED));
                            ui.scope(|ui| {
                                ui.set_max_width(380.);
                                ui.add(Label::new(RichText::new(value).size(14.).color(INK)).wrap());
                            });
                            ui.end_row();
                        };
                        for (label, value, _) in values(report, p, cells, limit) {
                            row(label, &value);
                        }
                    });
                    let mut heading = false;
                    for (i, other) in report.pages.iter().enumerate() {
                        if i == page { continue; }
                        let issues = notes(report, other, limit);
                        if issues.is_empty() { continue; }
                        if !heading {
                            ui.separator();
                            ui.label(RichText::new("Other pages").size(16.));
                            heading = true;
                        }
                        let text = issues.iter().map(|(_, v)| *v).collect::<Vec<_>>().join(" · ");
                        ui.colored_label(COLORS[issues[0].0], format!("Page {}  ·  {text}", i+1));
                    }
                });
            close
        });
    !response.inner && !response.should_close()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean_page() -> Page {
        let mut art = trimbox::Artwork::default();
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
        assert_eq!(color, RED);
        let file = File { path: "test.pdf".into(), scan: Some(Ok(r)) };
        assert_eq!(status(&file, 300), ERROR);
    }

    #[test]
    fn preview_keeps_untrusted_text_in_one_field_and_reports_failed_page() {
        let mut bad = clean_page();
        bad.artwork = Err("unreadable\nPage\t1".into());
        let r = Report { profiles: vec!["Profile\r\nEnd\t1".into()], pages: vec![clean_page(), bad] };
        let file = File { path: "test.pdf".into(), scan: Some(Ok(r)) };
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
        let mut file = File { path: "test.pdf".into(), scan: Some(Ok(r)) };
        assert_eq!(status(&file, 250), 1);
        assert!(quick_note(&file, 250).contains("Passed"));
        assert_eq!(status(&file, 251), WARN);
        assert!(quick_note(&file, 251).contains("More findings · 3"));
        let r = file.scan.as_mut().unwrap().as_mut().unwrap();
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
