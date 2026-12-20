use eframe::egui::*;

pub const INK: Color32 = Color32::from_rgb(28, 29, 31);
pub const MUTED: Color32 = Color32::from_rgb(101, 104, 111);
pub const LINE: Color32 = Color32::from_rgb(227, 228, 230);
pub const WHITE: Color32 = Color32::WHITE;

#[derive(Clone, Copy)]
pub struct Tone {
    pub fill: Color32,
    pub selected: Color32,
    pub accent: Color32,
    pub text: Color32,
}

impl Tone {
    pub fn hover_fill(self) -> Color32 {
        self.fill.lerp_to_gamma(self.selected, 0.45)
    }

    pub fn badge(self, p: &Painter, bounds: Rect, radius: u8, emphasis: f32) {
        let edge = self.fill.lerp_to_gamma(self.accent, emphasis);
        p.rect(bounds, radius, self.fill, (1., edge), StrokeKind::Inside);
    }
}

fn tone(fill: u32, selected: u32, accent: u32, text: u32) -> Tone {
    let rgb = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    Tone {
        fill: rgb(fill),
        selected: rgb(selected),
        accent: rgb(accent),
        text: rgb(text),
    }
}

pub struct Palette {
    pub ink: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub grey: Color32,
    // Same order as review::status: checking or preview only, passed, warnings, errors.
    pub status: [Tone; 4],
    pub warning: Tone,
    pub issue: Tone,
    warm_issue: Tone,
}

pub fn palette(dark: bool) -> Palette {
    let rgb = Color32::from_rgb;
    if dark {
        Palette {
            ink: rgb(242, 242, 244),
            muted: rgb(183, 186, 194),
            line: rgb(68, 70, 75),
            grey: rgb(43, 44, 47),
            status: [
                tone(0x2a2a2a, 0x393939, 0xababab, 0xd4d4d4),
                tone(0x0a3021, 0x11452e, 0x27d078, 0x49e593),
                tone(0x402b0c, 0x583a10, 0xffb429, 0xffcb55),
                tone(0x391d20, 0x50282a, 0xff5e56, 0xff847e),
            ],
            warning: tone(0x512a08, 0x603810, 0xff9f23, 0xffca71),
            issue: tone(0xa82835, 0xa82835, 0xff888c, 0xffffff),
            warm_issue: tone(0xa64822, 0xa64822, 0xff9b70, 0xffffff),
        }
    } else {
        Palette {
            ink: INK,
            muted: MUTED,
            line: LINE,
            grey: rgb(232, 233, 235),
            status: [
                tone(0xeaeaea, 0xdcdcdc, 0x878787, 0x505050),
                tone(0xe0f8e9, 0xc3eed6, 0x0caf60, 0x00733c),
                tone(0xfff3cf, 0xfee6a3, 0xf5a10a, 0x935100),
                tone(0xffe8e6, 0xfed7d3, 0xf44d48, 0xbf222e),
            ],
            warning: tone(0xfff8e7, 0xffedc4, 0xd67400, 0x853900),
            issue: tone(0xbc3340, 0xbc3340, 0x961827, 0xffffff),
            warm_issue: tone(0xbc4126, 0xbc4126, 0x972a0e, 0xffffff),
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
    let mut fonts = FontDefinitions::empty();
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
            .entry(family)
            .or_default()
            .insert(0, name.into());
    }
    ctx.set_fonts(fonts);
    for mode in [Theme::Light, Theme::Dark] {
        let colors = palette(mode == Theme::Dark);
        ctx.style_mut_of(mode, |s| {
            s.visuals.override_text_color = Some(colors.ink);
            s.visuals.selection.bg_fill = colors.status[1].fill;
            s.visuals.selection.stroke = Stroke::new(1_f32, colors.status[1].text);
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

pub fn style_file_scrollbar(ui: &mut Ui, colors: &Palette) {
    // Keep the row color visible under the floating scrollbar, even during a drag.
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.foreground_color = false;
    scroll.dormant_background_opacity = 0.;
    scroll.active_background_opacity = 0.;
    scroll.interact_background_opacity = 0.;
    scroll.dormant_handle_opacity = 0.34;
    scroll.active_handle_opacity = 0.50;
    scroll.interact_handle_opacity = 0.74;
    let widgets = &mut ui.visuals_mut().widgets;
    for state in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active] {
        state.bg_fill = colors.muted;
        state.corner_radius = 5.into();
    }
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

#[test]
fn issue_contrast_on_all_row_backgrounds() {
    let luminance = |c: Color32| {
        let c = Rgba::from(c);
        0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b()
    };
    let contrast = |a, b| {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    };
    for colors in [palette(false), palette(true)] {
        assert!(contrast(colors.warning.text, colors.warning.fill) >= 7.);
        for state in [2, 3] {
            let tone = colors.status[state];
            let chip = colors.cell_issue(state);
            assert!(contrast(chip.text, chip.fill) >= 4.5);
            let edge = chip.fill.lerp_to_gamma(chip.accent, 0.76);
            for row in [tone.fill, tone.hover_fill(), tone.selected] {
                assert!(contrast(edge, row) >= 3.);
            }
        }
        for tone in colors.status {
            for row in [tone.fill, tone.hover_fill(), tone.selected] {
                assert!(
                    contrast(tone.text, row) >= 4.5,
                    "Poor row contrast: {row:?}"
                );
                assert!(contrast(colors.ink, row) >= 7.);
                assert!(contrast(colors.issue.accent, row) >= 2.);
                assert!(contrast(colors.status[3].accent, row) >= 2.);
            }
        }
    }
}

#[test]
fn file_scrollbar_preserves_row_colors() {
    let ctx = Context::default();
    setup(&ctx);
    for mode in [Theme::Light, Theme::Dark] {
        ctx.set_theme(mode);
        let colors = palette(mode == Theme::Dark);
        let frame = |x| {
            let input = RawInput {
                screen_rect: Some(rect(0., 0., 300., 200.)),
                events: vec![Event::PointerMoved(pos2(x, 12.))],
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    style_file_scrollbar(ui, &colors);
                    ui.style_mut().animation_time = 0.;
                    ScrollArea::vertical().show(ui, |ui| {
                        ui.set_min_size(vec2(300., 1000.));
                    });
                });
            })
        };
        frame(100.);
        for x in [100., 299.] {
            frame(x);
            let output = frame(x);
            let mut handle = false;
            for shape in output.shapes {
                if let Shape::Rect(r) = shape.shape {
                    if r.rect.width() <= 11. && r.rect.right() >= 295. && r.fill.a() > 0 {
                        assert!(r.rect.height() < 100.);
                        assert!(r.fill.a() < 200);
                        let expected = colors.muted.gamma_multiply(r.fill.a() as f32 / 255.);
                        assert!(r.fill.to_array().iter().zip(expected.to_array())
                            .all(|(a, b)| a.abs_diff(b) <= 1));
                        handle = true;
                    }
                }
            }
            assert!(handle);
        }
    }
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
            for gray in [
                colors.status[0].fill,
                colors.status[0].selected,
                colors.status[0].accent,
                colors.status[0].text,
            ] {
                assert!(gray.r() == gray.g() && gray.g() == gray.b());
            }
            let neutral = colors.status[0].fill.r();
            assert!(if mode == Theme::Dark {
                (33..=49).contains(&neutral)
            } else {
                (226..243).contains(&neutral)
            });
            let style = ctx.style();
            assert_eq!(style.visuals.override_text_color, Some(colors.ink));
            assert_eq!(style.visuals.selection.bg_fill, colors.status[1].fill);
            assert_eq!(style.visuals.selection.stroke.color, colors.status[1].text);
            assert_ne!(colors.status[2].accent, colors.status[3].accent);
            assert_ne!(colors.status[1].fill, colors.status[2].fill);
            for tone in colors.status {
                let (base, selected) = (tone.fill, tone.selected);
                let (light, dark) = if mode == Theme::Dark {
                    (selected, base)
                } else {
                    (base, selected)
                };
                assert!(light.r() > dark.r() && light.g() > dark.g() && light.b() > dark.b());
            }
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
    let g = fitted_text(p, width, s, font, c);
    p.galley(pos2(x, y - g.size().y * 0.5), g, c);
}

pub fn fitted_text(
    p: &Painter,
    width: f32,
    s: &str,
    font: FontId,
    c: Color32,
) -> std::sync::Arc<Galley> {
    let mut job = text::LayoutJob::simple_singleline(s.into(), font, c);
    job.wrap = text::TextWrapping::truncate_at_width(width.max(1.));
    p.layout_job(job)
}

impl Palette {
    pub fn cell_issue(&self, state: usize) -> Tone {
        if state == 2 {
            self.warm_issue
        } else {
            self.issue
        }
    }
}

pub fn issue(p: &Painter, at: Pos2, width: f32, s: &str, font: FontId, tone: Tone) {
    let g = fitted_text(p, width, s, font, tone.text);
    let bounds = rect(at.x - 5., at.y - 11., g.size().x + 10., 22.);
    tone.badge(p, bounds, 6, 0.76);
    p.galley(at - vec2(0., g.size().y * 0.5), g, tone.text);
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
        "outline" => {
            path(&[(2., 15.), (9., 3.), (16., 15.)]);
            path(&[(5., 10.), (13., 10.)]);
            for (x, y) in [(9., 3.), (2., 15.), (16., 15.)] {
                p.circle_filled(v(x, y), 2.1 * scale, color);
            }
        }
        "crop" => {
            path(&[(4., 1.), (4., 14.), (17., 14.)]);
            path(&[(1., 4.), (14., 4.), (14., 17.)]);
        }
        "split" => {
            square(1., 3., 6., 12.);
            square(11., 3., 6., 12.);
            for y in [1., 6., 11., 16.] {
                p.line_segment([v(9., y), v(9., y + 1.)], stroke);
            }
        }
        "smart" => {
            square(1.5, 1.5, 13., 13.);
            path(&[(3., 11.), (6.5, 7.), (9., 10.)]);
            p.circle_filled(v(10.5, 5.), 1.25 * scale, color);
            p.rect_filled(Rect::from_two_pos(v(10., 10.), v(17., 17.)), 1, color);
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
    let image =
        resvg::tiny_skia::Pixmap::decode_png(include_bytes!(concat!(env!("OUT_DIR"), "/logo.png")))
            .unwrap();
    IconData {
        rgba: image
            .pixels()
            .iter()
            .flat_map(|p| {
                let c = p.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect(),
        width: image.width(),
        height: image.height(),
    }
}
