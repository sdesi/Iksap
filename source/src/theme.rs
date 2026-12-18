use eframe::egui::*;

pub const INK: Color32 = Color32::from_rgb(28, 29, 31);
pub const MUTED: Color32 = Color32::from_rgb(101, 104, 111);
pub const LINE: Color32 = Color32::from_rgb(227, 228, 230);
pub const GREY: Color32 = Color32::from_rgb(247, 247, 248);
pub const ORANGE: Color32 = Color32::from_rgb(232, 85, 11);
pub const PEACH: Color32 = Color32::from_rgb(255, 239, 227);
pub const GREEN: Color32 = Color32::from_rgb(0, 148, 106);
pub const RED: Color32 = Color32::from_rgb(204, 45, 75);
pub const WHITE: Color32 = Color32::WHITE;

pub fn setup(ctx: &Context) {
    ctx.set_visuals(Visuals::light());
    let mut fonts = FontDefinitions::default();
    for (name, family, bytes) in [
        ("Plex", FontFamily::Proportional, include_bytes!("fonts/Sans.ttf").as_slice()),
        ("Mono", FontFamily::Monospace, include_bytes!("fonts/IBMPlexMono-Regular.ttf").as_slice()),
    ] {
        fonts.font_data.insert(name.into(), FontData::from_static(bytes).into());
        fonts.families.get_mut(&family).unwrap().insert(0, name.into());
    }
    ctx.set_fonts(fonts);
    ctx.style_mut(|s| {
        s.visuals.override_text_color = Some(INK);
        s.visuals.selection.bg_fill = PEACH;
        s.visuals.selection.stroke = Stroke::new(1_f32, ORANGE);
        s.visuals.window_corner_radius = 6.into();
        s.visuals.window_shadow = Default::default();
        s.visuals.window_fill = WHITE;
        s.visuals.window_stroke = Stroke::new(1_f32, LINE);
        s.spacing.scroll.floating = true;
    });
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
pub fn line(p: &Painter, a: Pos2, b: Pos2, color: Color32) {
    p.line_segment([a, b], (1., color));
}
pub fn border(p: &Painter, r: Rect, radius: u8, color: Color32) {
    p.rect_stroke(r, radius, (1., color), StrokeKind::Inside);
}
pub fn text(p: &Painter, x: f32, y: f32, s: &str, size: f32, c: Color32) {
    p.text(pos2(x, y), Align2::LEFT_CENTER, s, FontId::proportional(size), c);
}
pub fn mono(p: &Painter, x: f32, y: f32, s: &str, size: f32, c: Color32) {
    p.text(pos2(x, y), Align2::LEFT_CENTER, s, FontId::monospace(size), c);
}
pub fn fit(p: &Painter, x: f32, y: f32, width: f32, s: &str, font: FontId, c: Color32) {
    let mut job = text::LayoutJob::simple_singleline(s.into(), font, c);
    job.wrap = text::TextWrapping::truncate_at_width(width.max(1.));
    let g = p.layout_job(job);
    p.galley(pos2(x, y - g.size().y * 0.5), g, c);
}

// Icons share an 18-point coordinate system.
pub fn icon(p: &Painter, center: Pos2, name: &str, color: Color32) {
    let v = |x: f32, y: f32| center + vec2(x - 9., y - 9.);
    let stroke = Stroke::new(1.35_f32, color);
    let path = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|&(x, y)| v(x, y)).collect(), stroke));
    };
    let square = |x, y, w, h| {
        p.rect_stroke(Rect::from_min_size(v(x, y), vec2(w, h)), 2, stroke, StrokeKind::Inside);
    };
    match name {
        "tray" => {
            path(&[(3., 12.), (3., 15.), (15., 15.), (15., 12.)]);
            path(&[(9., 2.), (9., 11.)]);
            path(&[(5., 7.), (9., 11.), (13., 7.)]);
        }
        "add" => {
            path(&[(2., 9.), (16., 9.)]);
            path(&[(9., 2.), (9., 16.)]);
        }
        "folder" => path(&[
            (2., 14.5),
            (2., 3.5),
            (7., 3.5),
            (9., 5.5),
            (16., 5.5),
            (16., 14.5),
            (2., 14.5),
            (2., 8.),
            (16., 8.),
        ]),
        "crop" => {
            path(&[(4., 1.), (4., 14.), (17., 14.)]);
            path(&[(1., 4.), (14., 4.), (14., 17.)]);
        }
        "copy" => {
            square(6., 6., 10., 10.);
            path(&[(4., 12.), (2., 12.), (2., 2.), (12., 2.), (12., 4.)]);
        }
        "bin" => {
            path(&[(4., 5.), (5., 16.), (13., 16.), (14., 5.)]);
            path(&[(2., 5.), (16., 5.)]);
            path(&[(7., 3.), (11., 3.)]);
        }
        "all" => {
            for x in [2., 10.] {
                for y in [2., 10.] {
                    square(x, y, 6., 6.);
                }
            }
        }
        "refresh" => {
            let points =
                (0..23).map(|i| center + Vec2::angled(-0.2 + i as f32 * 0.24) * 6.5).collect();
            p.add(Shape::line(points, stroke));
            path(&[(8., 4.), (13., 3.5), (13., 0.)]);
        }
        "search" => {
            p.circle_stroke(v(7., 7.), 5.3, stroke);
            path(&[(11., 11.), (16., 16.)]);
        }
        "left" => path(&[(11., 4.), (6., 9.), (11., 14.)]),
        "right" => path(&[(7., 4.), (12., 9.), (7., 14.)]),
        "close" => {
            path(&[(4., 4.), (14., 14.)]);
            path(&[(4., 14.), (14., 4.)]);
        }
        "pdf" => {
            path(&[(3., 1.), (11., 1.), (15., 5.), (15., 17.), (3., 17.), (3., 1.)]);
            path(&[(10., 1.), (10., 6.), (15., 6.)]);
            path(&[(6., 10.), (12., 10.)]);
            path(&[(6., 13.), (10., 13.)]);
        }
        _ => {}
    }
}

pub fn action(ui: &mut Ui, r: Rect, id: &str, label: &str, hint: &str, enabled: bool) -> bool {
    let resp = ui.interact(
        r,
        ui.id().with((id, label)),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let hot = enabled && (resp.hovered() || resp.has_focus());
    let p = ui.painter();
    let filled = id == "add";
    let bg = match (filled, hot) {
        (true, true) => Color32::from_gray(60),
        (true, false) => INK,
        (false, true) => Color32::from_gray(237),
        _ => WHITE,
    };
    let fg = if !enabled {
        Color32::from_gray(161)
    } else if filled {
        WHITE
    } else {
        INK
    };
    p.rect_filled(r, 6, bg);
    if !filled {
        border(p, r, 6, LINE);
    }
    if resp.has_focus() {
        border(p, r.expand(1.), 6, ORANGE);
    }
    let x = r.center().x
        - if label.is_empty() {
            0.
        } else {
            p.layout_no_wrap(label.into(), FontId::proportional(14.), fg).size().x / 2. + 4.
        };
    icon(p, pos2(x, r.center().y), id, fg);
    text(p, x + 16., r.center().y, label, 14., fg);
    let resp = if hint.is_empty() { resp } else { resp.on_hover_text(hint) };
    enabled && resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

pub fn paper(p: &Painter, r: Rect) {
    let (a, b) = (r.left_top(), r.right_bottom());
    let f = vec2(r.width() * 0.32, r.width() * 0.32);
    let corner = r.right_top();
    let left = corner - vec2(f.x, 0.);
    let bottom = corner + vec2(0., f.y);
    p.add(Shape::convex_polygon(
        vec![a, left, bottom, b, r.left_bottom()],
        WHITE,
        Stroke::new(1_f32, Color32::from_gray(206)),
    ));
    p.add(Shape::convex_polygon(vec![left, left + vec2(0., f.y), bottom], LINE, Stroke::NONE));
    let mid = r.center() + vec2(0., r.height() * 0.15);
    let badge = Rect::from_center_size(mid, vec2(r.width() * 0.82, r.height() * 0.31));
    p.rect_filled(badge, 3, PEACH);
    p.text(mid, Align2::CENTER_CENTER, "PDF", FontId::monospace(r.width() * 0.33), ORANGE);
}

pub fn logo() -> IconData {
    let mut rgba = Vec::new();
    for y in 0i32..32 {
        for x in 0i32..32 {
            let cross = |n: i32| {
                let dx = (x - n).abs();
                let dy = (y - n).abs();
                dx.min(dy) <= 1 && dx.max(dy) <= 6
            };
            let c = if cross(8) || cross(23) {
                WHITE
            } else if (13..=18).contains(&x) && (13..=18).contains(&y) {
                ORANGE
            } else {
                INK
            };
            rgba.extend(c.to_array());
        }
    }
    IconData { rgba, width: 32, height: 32 }
}
