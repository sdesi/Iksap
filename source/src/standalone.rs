use crate::{
    batch::{Batch, File},
    pane,
    theme::*,
    viewer::Viewer,
};
use eframe::egui::*;
use std::{
    io::{BufRead, Write},
    path::PathBuf,
    sync::mpsc,
};

pub fn run(file: PathBuf, limit: u32, linked: bool) -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([670., 768.])
            .with_min_inner_size([520., 510.])
            .with_icon(logo())
            .with_drag_and_drop(false),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Iksap",
        options,
        Box::new(move |cc| {
            setup(&cc.egui_ctx);
            let incoming = linked.then(|| {
                let ctx = cc.egui_ctx.clone();
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                        if line.is_empty() || tx.send(PathBuf::from(line)).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                    drop(tx);
                    ctx.request_repaint();
                });
                rx
            });
            let mut window = Window {
                incoming,
                limit,
                ..Default::default()
            };
            window.open(&cc.egui_ctx, file);
            Ok(Box::new(window))
        }),
    )
}

#[derive(Default)]
pub struct Modes {
    original: Option<PathBuf>,
    request: Option<(PathBuf, bool)>,
}

impl Modes {
    pub fn menu(&mut self, ui: &mut Ui, file: &File, alternate: bool) {
        if let Some(original) = &self.original {
            if ui.button("Back to layout").clicked() {
                self.request = Some((original.clone(), false));
                self.original = None;
                ui.close_menu();
            }
        } else if alternate {
            if ui.button("Back to layout").clicked() {
                self.request = Some((file.path.clone(), false));
                ui.close_menu();
            }
        } else if let Some(d) = file.design() {
            if d.can_switch
                && ui
                    .button(if d.layout {
                        "Thumbnails"
                    } else {
                        "Embedded PDF"
                    })
                    .clicked()
            {
                self.request = Some((file.path.clone(), true));
                ui.close_menu();
            }
            if d.related && ui.button("Related PDF").clicked() {
                self.original = Some(file.path.clone());
                self.request = Some((file.path.with_extension("pdf"), false));
                ui.close_menu();
            }
        }
    }
}

#[derive(Default)]
struct Window {
    modes: Modes,
    batch: Batch,
    viewer: Viewer,
    theme: WindowTheme,
    incoming: Option<mpsc::Receiver<PathBuf>>,
    limit: u32,
    page: usize,
    cells: Option<(u64, usize, [String; 6])>,
    file_state: usize,
}

impl Window {
    fn open(&mut self, ctx: &Context, file: PathBuf) {
        self.batch.clear();
        self.batch.alternate = false;
        self.viewer.clear();
        self.page = 0;
        self.cells = None;
        let path = std::path::absolute(&file).unwrap_or(file);
        ctx.send_viewport_cmd(ViewportCommand::Title(format!(
            "{} · Iksap",
            path.file_name().unwrap_or_default().to_string_lossy()
        )));
        self.batch.files.push(File { path, scan: None });
    }
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        let pressed = |key| {
            ctx.input(|i| {
                i.events
                    .iter()
                    .any(|e| matches!(e,Event::Key{key:k,pressed:true,repeat:false,..} if *k==key))
            })
        };
        if pressed(Key::Space) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if let Some(rx) = &self.incoming {
            let mut next = None;
            loop {
                match rx.try_recv() {
                    Ok(file) => next = Some(file),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                        return;
                    }
                }
            }
            if let Some(file) = next {
                self.modes = Default::default();
                self.open(ctx, file);
            }
            for (key, cmd) in [(Key::ArrowUp, "up"), (Key::ArrowDown, "down")] {
                if pressed(key) {
                    let _ = writeln!(std::io::stdout().lock(), "{cmd}");
                }
            }
        }
        if let Some((file, alt)) = self.modes.request.take() {
            self.open(ctx, file);
            self.batch.alternate = alt;
        }
        self.batch.poll(ctx);
        if let Some(copy) = self.batch.completed.take() {
            if self.incoming.is_some() {
                let _ = writeln!(
                    std::io::stdout().lock(),
                    "copy\t{}\t{}",
                    copy.source.display(),
                    copy.path.display()
                );
            }
            self.modes = Default::default();
            self.open(ctx, copy.path);
            ctx.request_repaint();
        }
        let rev = self.batch.revision;
        if self.cells.as_ref().is_none_or(|(r, _, _)| *r != rev) {
            self.file_state = crate::review::status(&self.batch.files[0], self.limit);
        }
        if !self
            .cells
            .as_ref()
            .is_some_and(|(r, p, _)| (*r, *p) == (rev, self.page))
        {
            let cells = self.batch.files[0]
                .rows()
                .nth(self.page)
                .unwrap_or_default();
            self.cells = Some((rev, self.page, cells));
        }
        let bg = self.theme.sync(ctx, frame);
        CentralPanel::default()
            .frame(Frame::NONE.fill(bg))
            .show(ctx, |ui| {
                let mut area = ui.max_rect().shrink(18.);
                let note = if self.batch.exporting() {
                    "Saving…"
                } else {
                    &self.batch.message
                };
                if !note.is_empty() {
                    area.max.y -= 24.;
                    let r = rect(area.left(), area.bottom(), area.width(), 24.);
                    fit(
                        ui.painter(),
                        r.left(),
                        r.center().y,
                        r.width(),
                        note,
                        FontId::proportional(13.),
                        palette(ui.visuals().dark_mode).muted,
                    );
                    ui.interact(r, Id::new("save-message"), Sense::hover())
                        .on_hover_text(note);
                }
                let neighbors = [
                    self.page
                        .checked_add(1)
                        .filter(|i| *i < self.batch.files[0].count()),
                    self.page.checked_sub(1),
                ]
                .map(|p| p.map(|i| (0, i)));
                pane::show(
                    ui,
                    &mut self.batch,
                    &mut self.viewer,
                    &mut self.page,
                    self.limit,
                    area,
                    &self.cells.as_ref().unwrap().2,
                    self.file_state,
                    neighbors,
                    Some(&mut self.modes),
                );
            });
    }
}
