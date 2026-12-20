use eframe::egui::{Context, ViewportCommand};
use std::{fs, io, path::PathBuf, process::Command};

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn ShowWindowAsync(hwnd: isize, cmd: i32) -> i32;
    fn IsWindowVisible(hwnd: isize) -> i32;
    fn IsIconic(hwnd: isize) -> i32;
    fn SetPropA(hwnd: isize, key: *const std::ffi::c_char, value: isize) -> i32;
}

// SVG рисуется в отдельном процессе. Внешние ссылки не загружаются.
pub fn render_svg(path: &std::path::Path) -> iksap::Result<()> {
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

pub enum Import {
    Selection(Vec<PathBuf>),
    Copy(crate::batch::SavedCopy),
}

#[derive(Default)]
pub struct Tray {
    #[cfg(windows)]
    window: isize,
    imports: Option<std::sync::mpsc::Receiver<Import>>,
    child: Option<std::sync::mpsc::Receiver<io::Result<()>>>,
}

#[cfg(windows)]
pub fn restore_running() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenEventA(access: u32, inherit: i32, name: *const std::ffi::c_char) -> isize;
        fn SetEvent(handle: isize) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }
    unsafe {
        let event = OpenEventA(2, 0, c"Local\\IksapReopen".as_ptr());
        if event == 0 {
            return false;
        }
        let restored = SetEvent(event) != 0;
        CloseHandle(event);
        restored
    }
}

impl Tray {
    pub fn hidden(&self) -> bool {
        #[cfg(windows)]
        if self.child.is_some() && self.window != 0 {
            return unsafe { IsWindowVisible(self.window) == 0 || IsIconic(self.window) != 0 };
        }
        false
    }

    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = _cc.window_handle() {
                if let RawWindowHandle::Win32(win) = handle.as_raw() {
                    let mut tray = Self {
                        window: win.hwnd.get(),
                        imports: None,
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
            SetPropA(self.window, c"Iksap.MinPpi".as_ptr(), limit as isize);
        }
    }

    pub fn selection(&self) -> Option<Import> {
        self.imports.as_ref()?.try_recv().ok()
    }

    pub fn update(&mut self, ctx: &Context, message: &mut String) {
        if let Some(rx) = &self.child {
            match rx.try_recv() {
                #[cfg(windows)]
                Ok(Err(err)) if err.kind() == io::ErrorKind::AlreadyExists => {
                    if std::env::args_os().len() == 1 && restore_running() {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                }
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
        #[cfg(windows)]
        let imports = {
            let (send, receive) = std::sync::mpsc::channel();
            self.imports = Some(receive);
            send
        };
        std::thread::spawn(move || {
            #[cfg(windows)]
            let result = run(window, limit, |files| {
                let _ = imports.send(files);
                ctx.request_repaint();
            });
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
fn run(window: isize, limit: u32, import: impl FnMut(Import)) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    if window == 0 {
        return Err(io::Error::other("Iksap window not found"));
    }
    let program = preview_program()?;
    let mut child = Command::new(&program)
        .arg(std::process::id().to_string())
        .arg(window.to_string())
        .arg(limit.to_string())
        .current_dir(program.parent().unwrap())
        .creation_flags(0x08000000)
        .stdout(std::process::Stdio::piped())
        .spawn()?;
    let stream = io::BufReader::new(child.stdout.take().unwrap());
    read_selections(stream, import)?;
    match child.wait()?.code() {
        Some(0) => Ok(()),
        Some(2) => Err(io::ErrorKind::AlreadyExists.into()),
        _ => Err(io::Error::other("Could not start preview")),
    }
}

#[cfg(any(windows, test))]
fn read_selections(input: impl io::BufRead, mut import: impl FnMut(Import)) -> io::Result<()> {
    let mut files = Vec::new();
    for line in input.lines() {
        let path = line?;
        if let Some((source, path)) = path.strip_prefix("copy\t").and_then(|s| s.split_once('\t')) {
            import(Import::Copy(crate::batch::SavedCopy {
                source: source.into(),
                path: path.into(),
            }));
        } else if !path.is_empty() {
            files.push(PathBuf::from(path));
        } else if !files.is_empty() {
            import(Import::Selection(std::mem::take(&mut files)));
        }
    }
    Ok(())
}

#[test]
fn import_complete_selections_only() {
    let mut groups = Vec::new();
    read_selections(
        "Обложка 1.pdf\r\nLogo.ai\r\n\r\nPhoto.jpg\n\npartial".as_bytes(),
        |event| {
            if let Import::Selection(paths) = event {
                groups.push(paths)
            }
        },
    )
    .unwrap();
    assert_eq!(
        groups,
        vec![
            vec![PathBuf::from("Обложка 1.pdf"), "Logo.ai".into()],
            vec!["Photo.jpg".into()]
        ]
    );
}

#[cfg(windows)]
pub fn preview_program() -> io::Result<PathBuf> {
    static INSTALL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = INSTALL.lock().unwrap();
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/IksapPreview.exe"));
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = root.join("Iksap").join("Preview");
    fs::create_dir_all(&dir)?;
    // Постоянный путь позволяет Windows запомнить настройку видимости значка.
    let program = dir.join("IksapPreview.exe");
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
