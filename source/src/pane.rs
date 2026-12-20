use crate::{
    batch::{Batch, Document},
    flat_action, review,
    theme::*,
    viewer::{Geometry, Viewer},
};
use eframe::egui::*;

// The main app and Space preview both draw this pane.
pub fn show(
    ui: &mut Ui,
    b: &mut Batch,
    viewer: &mut Viewer,
    page: &mut usize,
    threshold: u32,
    panel: Rect,
    cells: &[String; 6],
    file_state: usize,
    neighbors: [Option<(usize, usize)>; 2],
    mut standalone: Option<&mut crate::standalone::Modes>,
) {
    let colors = palette(ui.visuals().dark_mode);
    let p = ui.painter().clone();
    border(&p, panel, 7, colors.line);
    let x = panel.left() + 14.;
    let right = panel.right() - 14.;
    let width = right - x;
    let exporting = b.exporting();
    let f = &mut b.files[b.selected];
    let count = f.count();
    let picture = f.design().is_some_and(|doc| doc.source == "Image");
    let height = if let Some(image) = f.raster() {
        image.panel_height()
    } else if picture {
        0.
    } else if f.design().is_some() {
        117.
    } else {
        review::panel_height(width)
    };
    let info = rect(x, panel.bottom() - height - 9., width, height);
    let area = rect(x, 68., width, info.top() - 72.);
    let mut end = right;
    let mut turn: isize = 0;
    viewer.wheel_pages = standalone.is_some() && count > 1;
    viewer.alternate = b.alternate;
    viewer.highlight = None;
    let raster = f.raster().is_some();
    let split = f.pdf().is_some() && count > 1;
    if raster {
        end -= 36.;
    } else if f.design().is_none() {
        end -= if split { 108. } else { 72. };
    }
    if count > 1 {
        if ui.input(|i| i.key_pressed(Key::ArrowLeft)) {
            turn = -1;
        }
        if ui.input(|i| i.key_pressed(Key::ArrowRight)) {
            turn = 1;
        }
        if viewer.wheel_pages && ui.rect_contains_pointer(area) {
            let wheel = ui.input(|i| {
                if i.modifiers.ctrl {
                    0.
                } else {
                    i.raw_scroll_delta.y
                }
            });
            if wheel != 0. {
                turn = if wheel > 0. { -1 } else { 1 };
            }
        }
        for (id, delta, hint) in [("right", 1, "Next page"), ("left", -1, "Previous page")] {
            end -= 28.;
            let button = rect(end, 29., 28., 32.);
            if page.saturating_add_signed(delta) == *page
                || page.saturating_add_signed(delta) >= count
            {
                icon(&p, button.center(), id, colors.muted);
            } else if flat_action(ui, button, id, "", hint) {
                turn = delta;
            }
        }
    }
    if let Some(Ok(Document::Pdf(_, layers))) = &mut f.scan
        && !layers.names.is_empty()
    {
        end -= 76.;
        ui.scope_builder(UiBuilder::new().max_rect(rect(end, 34., 74., 24.)), |ui| {
            ui.menu_button("Layers", |ui| {
                ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                    for (i, name) in layers.names.iter().enumerate() {
                        let mut visible = layers.bits.as_bytes()[i] == b'1';
                        ui.push_id(i, |ui| {
                            if ui.checkbox(&mut visible, name).changed() {
                                layers
                                    .bits
                                    .replace_range(i..i + 1, if visible { "1" } else { "0" });
                            }
                        });
                    }
                });
                if ui.button("Reset").clicked() {
                    layers.bits.clone_from(&layers.initial);
                }
            });
        });
    }
    let image_label = f.raster().map(|image| image.badge(threshold));
    let label = image_label.as_deref().unwrap_or(match file_state {
        0 if f.scan.is_none() => "Checking…",
        0 => "Preview only",
        1 => "Passed",
        2 => "Warnings",
        _ => "Errors",
    });
    let tone = colors.status[file_state];
    let ink = tone.text;
    let badge = p.layout_no_wrap(label.into(), FontId::proportional(13.), ink);
    let mark = if file_state == 0 { 0. } else { 16. };
    let badge_width = badge.size().x + 18. + mark;
    let name = fitted_text(
        &p,
        end - x - badge_width - 16.,
        &f.name(),
        FontId::proportional(17.),
        colors.ink,
    );
    let title = rect(x, 29., name.size().x + 5., 32.);
    p.galley(pos2(x, 45. - name.size().y * 0.5), name, colors.ink);
    let bounds = rect(title.right() + 5., 34., badge_width, 22.);
    tone.badge(&p, bounds, 7, 0.55);
    let c = pos2(bounds.left() + 14., bounds.center().y);
    let stroke = Stroke::new(1.6_f32, ink);
    match file_state {
        1 => {
            p.add(Shape::line(
                vec![c + vec2(-5., 0.), c + vec2(-1.5, 3.5), c + vec2(5., -4.)],
                stroke,
            ));
        }
        2 => {
            p.add(Shape::closed_line(
                vec![c + vec2(0., -5.7), c + vec2(6., 4.7), c + vec2(-6., 4.7)],
                Stroke::new(1.25_f32, ink),
            ));
            p.line_segment([c - vec2(0., 1.8), c + vec2(0., 0.8)], stroke);
            p.circle_filled(c + vec2(0., 2.6), 0.85, ink);
        }
        3 => {
            for dx in [-4., 4.] {
                let d = vec2(dx, 4.);
                p.line_segment([c - d, c + d], stroke);
            }
        }
        _ => {}
    }
    p.galley(
        bounds.center() + vec2(mark * 0.5, 0.) - badge.size() * 0.5,
        badge,
        ink,
    );
    ui.interact(bounds, Id::new("document-status"), Sense::hover())
        .on_hover_ui(|ui| {
            ui.set_max_width(360.);
            let note = match &f.scan {
                None => "Waiting for analysis".into(),
                Some(Err(message)) => message.clone(),
                Some(Ok(Document::Design(d))) if d.notice.is_empty() => {
                    "Full preflight is available for PDF files only".into()
                }
                _ => review::quick_note(f, threshold),
            };
            ui.label(note);
        });
    ui.interact(title, Id::new("document-title"), Sense::click())
        .on_hover_text(f.path.display().to_string())
        .context_menu(|ui| {
            if let Some(modes) = standalone.as_mut() {
                modes.menu(ui, f, b.alternate);
            }
            if ui.button("Fit to window").clicked() {
                viewer.zoom = 1.;
                ui.close_menu();
            }
            if ui
                .button(if viewer.hide_boxes {
                    "Show guides"
                } else {
                    "Hide guides"
                })
                .clicked()
            {
                viewer.hide_boxes = !viewer.hide_boxes;
                ui.close_menu();
            }
        });
    let index = *page;
    if turn != 0 && count > 1 {
        *page = index.saturating_add_signed(turn).min(count - 1);
        ui.ctx().request_repaint();
    }
    if let Some(image) = f.raster() {
        let action = rect(right - 32., 29., 32., 32.);
        let export = if exporting {
            icon(&p, action.center(), "smart", colors.muted);
            false
        } else {
            flat_action(
                ui,
                action,
                "smart",
                "",
                "Save PSD with embedded Smart Object",
            )
        };
        image.panel(ui, info, threshold, &f.path);
        viewer.show(
            ui,
            area,
            (&f.path, 0, None),
            Geometry::Raster(image),
            [None, None],
        );
        if export {
            b.export(ui.ctx());
        }
        return;
    }
    if let Some(Ok(Document::Design(doc))) = &mut f.scan {
        if !picture {
            doc.panel(ui, info, &f.path, index);
        }
        let mode = if doc.source == "PDF" {
            "PDF"
        } else {
            doc.mode.as_str()
        };
        viewer.show(
            ui,
            area,
            (&f.path, index, Some(&doc.bits)),
            Geometry::Board(doc.boards[index].size, mode),
            [None, None],
        );
        return;
    }
    let f = &b.files[b.selected];
    let (can_trim, trim_hint) = match f.pdf() {
        Some(report) => {
            let missing = report
                .pages
                .iter()
                .filter(|p| p.size_source != "TrimBox")
                .count();
            if missing == report.pages.len() {
                (false, "No TrimBox. Trim size unknown")
            } else if report
                .pages
                .iter()
                .filter(|p| p.size_source == "TrimBox")
                .all(|p| {
                    ["MediaBox", "CropBox", "BleedBox", "TrimBox"]
                        .iter()
                        .all(|name| {
                            p.boxes
                                .iter()
                                .any(|b| b.name == *name && b.edges == [0., 0., 1., 1.])
                        })
                })
            {
                (false, "Already trimmed to TrimBox")
            } else if missing > 0 {
                (true, "Pages without a TrimBox will stay unchanged")
            } else {
                (true, "Trim PDF")
            }
        }
        _ => (false, "Preflight required"),
    };
    let mut button = |dx, id: &'static str, enabled, hint: &'static str| {
        let r = rect(right - dx, 29., 32., 32.);
        if enabled && !b.exporting() && !b.alternate {
            return flat_action(ui, r, id, "", hint);
        }
        icon(&p, r.center(), id, Color32::from_gray(165));
        ui.interact(r, Id::new(("disabled", id)), Sense::hover())
            .on_hover_text(if b.alternate {
                "Only available for PDF files"
            } else if b.exporting() {
                "Saving PDF…"
            } else {
                hint
            });
        false
    };
    let trim_clicked = button(32., "crop", can_trim, trim_hint);
    let split_clicked = split && button(104., "split", true, "Split into single-page PDFs");
    let text = f.pdf().is_some_and(|r| {
        r.pages
            .iter()
            .any(|p| p.artwork.as_ref().is_ok_and(|a| a.live_text))
    });
    let missing = f.pdf().is_some_and(|r| {
        r.pages.iter().any(|p| {
            p.artwork
                .as_ref()
                .is_ok_and(|a| !a.checks.missing_fonts.is_empty() || a.checks.unknown_font)
        })
    });
    let outline_clicked = button(
        68.,
        "outline",
        text,
        if !text {
            "No live text found"
        } else if missing {
            "Outline fonts · Unembedded fonts may be substituted"
        } else {
            "Outline fonts"
        },
    );
    let Some(report) = f.pdf() else {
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

    viewer.highlight = review::columns(ui, info, &f.path, report, index, cells, threshold);
    let visible = match &f.scan {
        Some(Ok(Document::Pdf(_, layers))) if b.alternate => Some(layers.bits.as_str()),
        Some(Ok(Document::Pdf(_, layers))) => layers.visibility(),
        _ => None,
    };
    let neighbors = neighbors.map(|item| {
        item.and_then(|(i, j)| {
            let file = &b.files[i];
            if let Some(Ok(Document::Pdf(_, layers))) = &file.scan
                && layers.visibility().is_none()
                && !b.alternate
            {
                Some((file.path.as_path(), j, None))
            } else {
                None
            }
        })
    });
    viewer.show(
        ui,
        area,
        (&f.path, index, visible),
        Geometry::Pdf(&report.pages[index]),
        neighbors,
    );
    if split_clicked {
        b.export(ui.ctx());
    } else if trim_clicked {
        b.save_copy(ui.ctx(), crate::batch::Operation::Trim);
    } else if outline_clicked {
        b.save_copy(ui.ctx(), crate::batch::Operation::Outline);
    }
}
