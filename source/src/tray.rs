use eframe::egui::{Context, ViewportCommand};
use std::{fs, io, path::PathBuf, process::Command};

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn ShowWindowAsync(hwnd: isize, cmd: i32) -> i32;
    fn SetPropA(hwnd: isize, key: *const std::ffi::c_char, value: isize) -> i32;
}

// SVG рисуется в отдельном процессе. Внешние ссылки не загружаются.
pub fn render_svg(path: &std::path::Path) -> trimbox::Result<()> {
    use resvg::{tiny_skia, usvg};
    use std::io::{Read, Write};
    const LIMIT: u64 = 32 << 20;
    let mut data = Vec::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err("SVG too large".into());
    }
    let fonts = usvg::FontdbResolver::system();
    let mut resolvers = usvg::Resolvers {
        font: &fonts,
        ..Default::default()
    };
    resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
    let tree = usvg::Tree::from_data(&data, &usvg::Options::default(), &resolvers)?;
    let size = tree.size();
    let scale = 2400. / size.width().max(size.height());
    let w = (size.width() * scale).round().clamp(1., 2400.) as u32;
    let h = (size.height() * scale).round().clamp(1., 2400.) as u32;
    let mut pixels = tiny_skia::Pixmap::new(w, h).ok_or("Invalid dimensions")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixels.as_mut(),
    );
    io::stdout().lock().write_all(&pixels.encode_png()?)?;
    Ok(())
}

#[derive(Default)]
pub struct Tray {
    #[cfg(windows)]
    window: isize,
    child: Option<std::sync::mpsc::Receiver<io::Result<()>>>,
}

impl Tray {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = _cc.window_handle() {
                if let RawWindowHandle::Win32(win) = handle.as_raw() {
                    let mut tray = Self {
                        window: win.hwnd.get(),
                        child: None,
                    };
                    tray.start(&_cc.egui_ctx, 300);
                    return tray;
                }
            }
        }
        Self::default()
    }

    pub fn set_limit(&self, limit: u32) {
        #[cfg(windows)]
        unsafe {
            SetPropA(self.window, c"TrimBox.MinPpi".as_ptr(), limit as isize);
        }
    }

    pub fn update(&mut self, ctx: &Context, message: &mut String) {
        if let Some(rx) = &self.child {
            match rx.try_recv() {
                Ok(Err(err)) => *message = format!("Preview failed · {err}"),
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    if ctx.input(|i| i.viewport().close_requested()) {
                        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                        #[cfg(windows)]
                        unsafe {
                            ShowWindowAsync(self.window, 0);
                        }
                    }
                    return;
                }
                Ok(Ok(())) => ctx.send_viewport_cmd(ViewportCommand::Close),
                Err(_) => *message = "Tray unavailable".into(),
            }
            self.child = None;
        }
    }

    fn start(&mut self, ctx: &Context, limit: u32) {
        let ctx = ctx.clone();
        // После сбоя дочернего процесса eframe не получает кадры до возврата окна.
        #[cfg(windows)]
        let window = self.window;
        let (tx, rx) = std::sync::mpsc::channel();
        self.child = Some(rx);
        std::thread::spawn(move || {
            #[cfg(windows)]
            let result = run(window, limit);
            #[cfg(not(windows))]
            let result = run();
            let failed = result.is_err();
            let _ = tx.send(result);
            #[cfg(windows)]
            if window != 0 {
                // Wake a hidden eframe window to process Exit or report a helper failure.
                unsafe { ShowWindowAsync(window, if failed { 9 } else { 4 }) };
            }
            ctx.request_repaint();
        });
    }
}

#[cfg(windows)]
fn run(window: isize, limit: u32) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    if window == 0 {
        return Err(io::Error::other("Studio window not found"));
    }
    let program = preview_program()?;
    let result = Command::new(&program)
        .arg(std::process::id().to_string())
        .arg(window.to_string())
        .arg(limit.to_string())
        .current_dir(program.parent().unwrap())
        .creation_flags(0x08000000)
        .status();
    match result?.code() {
        Some(0) => Ok(()),
        Some(2) => Err(io::Error::other("Iksap is already running in the tray")),
        _ => Err(io::Error::other("Could not start preview")),
    }
}

#[cfg(windows)]
pub fn preview_program() -> io::Result<PathBuf> {
    static INSTALL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = INSTALL.lock().unwrap();
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/StudioPreview.exe"));
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = root.join("TrimBox").join("Preview");
    fs::create_dir_all(&dir)?;
    // Постоянный путь позволяет Windows запомнить настройку видимости значка.
    let program = dir.join("StudioPreview.exe");
    if !fs::read(&program).is_ok_and(|stored| stored == bytes.as_slice()) {
        let staging = dir.join(format!("preview-{}.tmp", std::process::id()));
        fs::write(&staging, bytes)?;
        if let Err(e) = fs::rename(&staging, &program) {
            let _ = fs::remove_file(staging);
            return Err(e);
        }
    }
    Ok(program)
}

#[cfg(not(windows))]
fn run() -> io::Result<()> {
    Err(io::Error::other("Explorer preview requires Windows"))
}
