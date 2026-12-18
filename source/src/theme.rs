use eframe::egui::*;

pub const INK: Color32 = Color32::from_rgb(28, 29, 31);
pub const MUTED: Color32 = Color32::from_rgb(101, 104, 111);
pub const LINE: Color32 = Color32::from_rgb(227, 228, 230);
pub const ORANGE: Color32 = Color32::from_rgb(232, 85, 11);
pub const PEACH: Color32 = Color32::from_rgb(255, 239, 227);
pub const GREEN: Color32 = Color32::from_rgb(0, 148, 106);
pub const RED: Color32 = Color32::from_rgb(204, 45, 75);
pub const WHITE: Color32 = Color32::WHITE;

pub struct Palette {
    pub ink: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub grey: Color32,
    pub orange: Color32,
    pub peach: Color32,
    pub selected: Color32,
    pub groups: [Color32; 2],
    pub status: [Color32; 4],
    pub shade: Color32,
}

pub fn palette(dark: bool) -> Palette {
    let rgb = Color32::from_rgb;
    if dark {
        let ink = rgb(242, 242, 244);
        let orange = rgb(255, 154, 94);
        Palette {
            ink,
            orange,
            muted: rgb(183, 186, 194),
            line: rgb(68, 70, 75),
            grey: rgb(43, 44, 47),
            peach: rgb(78, 49, 35),
            selected: rgb(62, 45, 36),
            groups: [rgb(33, 46, 60), rgb(46, 39, 58)],
            status: [ink, rgb(89, 211, 167), orange, rgb(255, 118, 144)],
            shade: WHITE,
        }
    } else {
        Palette {
            ink: INK,
            muted: MUTED,
            line: LINE,
            grey: rgb(232, 233, 235),
            orange: ORANGE,
            peach: PEACH,
            selected: rgb(255, 237, 222),
            groups: [rgb(229, 239, 250), rgb(239, 234, 249)],
            status: [INK, GREEN, ORANGE, RED],
            shade: Color32::BLACK,
        }
    }
}

#[derive(Default)]
pub struct WindowTheme {
    current: Option<Theme>,
    background: Color32,
}

impl WindowTheme {
    pub fn sync(&mut self, ctx: &Context, _frame: &eframe::Frame) -> Color32 {
        let theme = ctx.theme();
        if self.current != Some(theme) {
            self.current = Some(theme);
            let dark = theme == Theme::Dark;
            self.background = Color32::from_gray(if dark { 32 } else { 243 });
            #[cfg(windows)]
            {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                if let Ok(handle) = _frame.window_handle() {
                    if let RawWindowHandle::Win32(win) = handle.as_raw() {
                        self.background = caption(win.hwnd.get(), dark, self.background);
                    }
                }
            }
        }
        self.background
    }
}

#[cfg(windows)]
fn caption(hwnd: isize, dark: bool, fill: Color32) -> Color32 {
    #[link(name = "dwmapi", kind = "raw-dylib")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: isize, attribute: u32, value: *const u32, size: u32) -> i32;
    }
    let set = |key, value: u32| unsafe { DwmSetWindowAttribute(hwnd, key, &value, 4) >= 0 };
    // Windows 10 uses the system caption. Windows 11 can also set its exact fill.
    let immersive = set(20, dark as u32) || set(19, dark as u32);
    if set(35, u32::from(fill.r()) * 0x010101) {
        fill
    } else if dark && immersive {
        Color32::BLACK
    } else if dark {
        fill
    } else {
        WHITE
    }
}

pub fn setup(ctx: &Context) {
    ctx.set_theme(ThemePreference::System);
    let mut fonts = FontDefinitions::default();
    for (name, family, bytes) in [
        (
            "Plex",
            FontFamily::Proportional,
            include_bytes!("fonts/Sans.ttf").as_slice(),
        ),
        (
            "Mono",
            FontFamily::Monospace,
            include_bytes!("fonts/IBMPlexMono-Regular.ttf").as_slice(),
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(bytes).into());
        fonts
            .families
            .get_mut(&family)
            .unwrap()
            .insert(0, name.into());
    }
    ctx.set_fonts(fonts);
    for mode in [Theme::Light, Theme::Dark] {
        let colors = palette(mode == Theme::Dark);
        ctx.style_mut_of(mode, |s| {
            s.visuals.override_text_color = Some(colors.ink);
            s.visuals.selection.bg_fill = colors.peach;
            s.visuals.selection.stroke = Stroke::new(1_f32, colors.orange);
            s.visuals.window_corner_radius = 6.into();
            s.visuals.window_shadow = Default::default();
            s.visuals.window_fill = if mode == Theme::Dark {
                Color32::from_gray(38)
            } else {
                WHITE
            };
            s.visuals.window_stroke = Stroke::new(1_f32, colors.line);
            s.spacing.scroll.floating = true;
        });
    }
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

#[test]
fn follows_system_theme_in_both_directions() {
    let ctx = Context::default();
    setup(&ctx);
    for mode in [Theme::Light, Theme::Dark, Theme::Light] {
        let input = RawInput {
            system_theme: Some(mode),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            assert_eq!(ctx.theme(), mode);
            let colors = palette(mode == Theme::Dark);
            let style = ctx.style();
            assert_eq!(style.visuals.override_text_color, Some(colors.ink));
            assert_eq!(style.visuals.selection.bg_fill, colors.peach);
            assert_ne!(colors.status[2], colors.status[3]);
            assert_ne!(colors.groups[0], colors.groups[1]);
        });
    }
}
pub fn line(p: &Painter, a: Pos2, b: Pos2, color: Color32) {
    p.line_segment([a, b], (1., color));
}
pub fn border(p: &Painter, r: Rect, radius: u8, color: Color32) {
    p.rect_stroke(r, radius, (1., color), StrokeKind::Inside);
}
pub fn text(p: &Painter, x: f32, y: f32, s: &str, size: f32, c: Color32) {
    p.text(
        pos2(x, y),
        Align2::LEFT_CENTER,
        s,
        FontId::proportional(size),
        c,
    );
}
pub fn fit(p: &Painter, x: f32, y: f32, width: f32, s: &str, font: FontId, c: Color32) {
    let mut job = text::LayoutJob::simple_singleline(s.into(), font, c);
    job.wrap = text::TextWrapping::truncate_at_width(width.max(1.));
    let g = p.layout_job(job);
    p.galley(pos2(x, y - g.size().y * 0.5), g, c);
}

// Icons share an 18-point coordinate system.
pub fn icon(p: &Painter, center: Pos2, name: &str, color: Color32) {
    scaled_icon(p, center, name, color, 1.);
}

pub fn scaled_icon(p: &Painter, center: Pos2, name: &str, color: Color32, scale: f32) {
    let v = |x: f32, y: f32| center + vec2(x - 9., y - 9.) * scale;
    let stroke = Stroke::new(1.35_f32 * scale, color);
    let path = |pts: &[(f32, f32)]| {
        p.add(Shape::line(
            pts.iter().map(|&(x, y)| v(x, y)).collect(),
            stroke,
        ));
    };
    let square = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(v(x, y), vec2(w, h) * scale),
            2,
            stroke,
            StrokeKind::Inside,
        );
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
            let points = (0..23)
                .map(|i| center + Vec2::angled(-0.2 + i as f32 * 0.24) * 6.5)
                .collect();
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
            path(&[
                (3., 1.),
                (11., 1.),
                (15., 5.),
                (15., 17.),
                (3., 17.),
                (3., 1.),
            ]);
            path(&[(10., 1.), (10., 6.), (15., 6.)]);
            path(&[(6., 10.), (12., 10.)]);
            path(&[(6., 13.), (10., 13.)]);
        }
        _ => {}
    }
}

pub fn logo() -> IconData {
    IconData {
        rgba: [0, 0, 0, 255].repeat(32 * 32),
        width: 32,
        height: 32,
    }
}
