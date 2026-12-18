use eframe::egui::Context;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
};
use iksap::Report;

pub type Scan = Result<Report, String>;

fn is_pdf(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

fn find_pdfs(mut folders: Vec<PathBuf>) -> (Vec<PathBuf>, usize) {
    let mut files = Vec::new();
    let mut skipped = 0;
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(folder) else {
            skipped += 1;
            continue;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                skipped += 1;
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                skipped += 1;
                continue;
            };
            if kind.is_dir() {
                // Не заходим в точки соединения Windows и символьные ссылки.
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if !entry.metadata().is_ok_and(|m| m.file_attributes() & 0x400 == 0) {
                        continue;
                    }
                }
                folders.push(entry.path());
            } else if kind.is_file() && is_pdf(&entry.path()) {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    (files, skipped)
}

pub fn open_pdf(path: &Path) -> Result<(), String> {
    if !is_pdf(path) || !path.is_file() {
        return Err("Source PDF not found".into());
    }
    open_document(&std::path::absolute(path).map_err(|e| e.to_string())?)
}

#[cfg(windows)]
fn open_document(path: &Path) -> Result<(), String> {
    use std::{os::windows::ffi::OsStrExt, ptr::null};
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            window: isize,
            verb: *const u16,
            file: *const u16,
            args: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }
    let file: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let open: Vec<u16> = "open\0".encode_utf16().collect();
    // Передаём путь напрямую оболочке Windows, без разбора командной строки.
    let code = unsafe { ShellExecuteW(0, open.as_ptr(), file.as_ptr(), null(), null(), 1) };
    match code {
        33.. => Ok(()),
        31 => Err("No default PDF application".into()),
        _ => Err(format!("Could not open PDF (code {code})")),
    }
}

#[cfg(not(windows))]
fn open_document(path: &Path) -> Result<(), String> {
    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    std::process::Command::new(opener).arg(path).spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn background<T: Send + 'static>(
    ctx: &Context,
    job: impl FnOnce() -> T + Send + std::panic::UnwindSafe + 'static,
) -> Receiver<T> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        if let Ok(result) = std::panic::catch_unwind(job) {
            let _ = tx.send(result);
        }
        drop(tx);
        ctx.request_repaint();
    });
    rx
}

pub struct File {
    pub path: PathBuf,
    pub scan: Option<Scan>,
}

impl File {
    pub fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
    pub fn rows(&self) -> impl Iterator<Item = [String; 6]> + '_ {
        let (message, report) = match &self.scan {
            None => (Some("Queued".into()), None),
            Some(Err(e)) => (Some(format!("Error — {e}")), None),
            Some(Ok(r)) => (None, Some(r)),
        };
        message.into_iter().map(|message| {
            let mut cells: [String; 6] = Default::default();
            cells[0] = message;
            cells
        }).chain(report.into_iter().flat_map(Self::checked_rows))
    }

    pub fn checked_rows(report: &Report) -> impl Iterator<Item = [String; 6]> + '_ {
        let profile = if report.profiles.is_empty() {
            "Not specified".into()
        } else {
            report.profiles.join(", ")
        };
        report
            .pages
            .iter()
            .enumerate()
            .map(move |(i, p)| {
                let [w, h] = p.size_mm;
                let size = format!("{} × {} ({})", mm(w), mm(h), p.size_source);
                let bleed = match p.bleed_mm {
                    Some(edges) => {
                        let values = edges.map(mm);
                        if values.iter().all(|v| v == &values[0]) {
                            values[0].clone()
                        } else {
                            values.join(" / ")
                        }
                    }
                    None => "Unknown".into(),
                };
                let (ppi, text) = match &p.artwork {
                    Ok(a) => (
                        match a.ppi {
                            None => "No images".into(),
                            Some((lo, hi)) if lo.round() == hi.round() => format!("{lo:.0}"),
                            Some((lo, hi)) => format!("{lo:.0}–{hi:.0}"),
                        },
                        if a.live_text { "Yes" } else { "No" }.into(),
                    ),
                    Err(e) => (format!("Error — {e}"), "Unknown".into()),
                };
                [(i + 1).to_string(), size, bleed, profile.clone(), ppi, text]
            })
    }
}

pub fn mm(n: f64) -> String {
    format!("{n:.2}").trim_end_matches('0').trim_end_matches('.').to_owned()
}

pub const HEAD: [&str; 7] =
    ["File", "Page", "Size, mm", "Bleed, mm", "Profile", "PPI", "Live text"];

#[derive(Default)]
pub struct Batch {
    pub files: Vec<File>,
    pub revision: u64,
    pub selected: usize,
    pub message: String,
    active: Option<Receiver<(usize, Scan)>>,
    folders: Vec<PathBuf>,
    search: Option<Receiver<(Vec<PathBuf>, usize)>>,
    export: Option<(PathBuf, PathBuf)>,
    saving: Option<Receiver<String>>,
}

impl Batch {
    pub fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.message.clear();
        let mut files = Vec::new();
        for path in paths {
            if path.is_dir() {
                self.folders.push(path);
            } else if is_pdf(&path) {
                files.push(path);
            }
        }
        self.add_files(files);
    }

    fn add_files(&mut self, files: Vec<PathBuf>) {
        let before = self.files.len();
        let mut known: HashSet<_> = self.files.iter().map(|f| f.path.clone()).collect();
        for path in files {
            let path = std::path::absolute(&path).unwrap_or(path);
            if known.insert(path.clone()) {
                self.files.push(File { path, scan: None });
            }
        }
        if self.files.len() > before {
            self.revision += 1;
            self.selected = before;
        } else if !self.searching() {
            self.message = "No new PDFs".into();
        }
    }

    pub fn searching(&self) -> bool {
        self.search.is_some() || !self.folders.is_empty()
    }

    pub fn exporting(&self) -> bool {
        self.export.is_some() || self.saving.is_some()
    }

    pub fn save_trimmed(&mut self, ctx: &Context) {
        let source = &self.files[self.selected].path;
        let stem = source.file_stem().unwrap_or_default().to_string_lossy();
        let dialog = rfd::FileDialog::new()
            .set_title("Save trimmed PDF")
            .set_directory(source.parent().unwrap_or(Path::new(".")))
            .set_file_name(format!("{stem} - trimmed.pdf"))
            .add_filter("PDF", &["pdf"]);
        if let Some(mut output) = dialog.save_file() {
            if !is_pdf(&output) {
                output.set_extension("pdf");
            }
            self.export = Some((source.clone(), output));
            self.message.clear();
            ctx.request_repaint();
        }
    }
    pub fn pick(&mut self) {
        if let Some(paths) = rfd::FileDialog::new()
            .set_title("Add PDFs")
            .add_filter("PDF", &["pdf"])
            .pick_files()
        {
            self.add(paths);
        }
    }
    pub fn folder(&mut self) {
        if let Some(dir) = rfd::FileDialog::new().set_title("Open folder").pick_folder() {
            self.add([dir]);
        }
    }
    pub fn refresh(&mut self) {
        self.active = None;
        self.revision += 1;
        for file in &mut self.files {
            file.scan = None;
        }
        self.message.clear();
    }
    pub fn remove(&mut self) {
        if self.selected < self.files.len() {
            self.active = None;
            self.revision += 1;
            self.files.remove(self.selected);
            self.selected = self.selected.min(self.files.len().saturating_sub(1));
        }
        self.message.clear();
    }
    pub fn clear(&mut self) {
        self.active = None;
        self.folders.clear();
        self.search = None;
        self.revision += 1;
        self.files.clear();
        self.selected = 0;
        self.message.clear();
    }
    pub fn copy(&mut self, ctx: &Context) {
        let mut text = HEAD.join("\t");
        for file in &self.files {
            for row in file.rows() {
                text.push_str(&format!("\n{}\t{}", file.path.display(), row.join("\t")));
            }
        }
        ctx.copy_text(text);
        self.message = "Table copied".into();
    }
    pub fn done(&self) -> usize {
        self.files.iter().filter(|f| f.scan.is_some()).count()
    }

    fn update_folders(&mut self, ctx: &Context) {
        if let Some(rx) = &self.search {
            let result = rx.try_recv();
            if matches!(result, Err(TryRecvError::Empty)) {
                return;
            }
            self.search = None;
            match result {
                Ok((paths, skipped)) => {
                    self.add_files(paths);
                    if skipped > 0 {
                        self.message = format!("Unreadable items · {skipped}");
                    }
                }
                Err(_) => self.message = "Search interrupted".into(),
            }
        }
        if !self.folders.is_empty() {
            let folders = std::mem::take(&mut self.folders);
            self.search = Some(background(ctx, move || find_pdfs(folders)));
        }
    }

    // One background job at a time bounds memory use with large print files.
    pub fn update(&mut self, ctx: &Context) {
        let paths = ctx.input(|i| {
            i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect::<Vec<_>>()
        });
        if !paths.is_empty() {
            self.add(paths);
        }
        if ctx.input_mut(|i| i.consume_key(eframe::egui::Modifiers::CTRL, eframe::egui::Key::O)) {
            self.pick();
        }
        self.update_folders(ctx);
        if let Some(rx) = &self.saving {
            self.message = match rx.try_recv() {
                Ok(message) => message,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => "Save interrupted".into(),
            };
            self.saving = None;
        }
        if let Some(rx) = &self.active {
            loop {
                match rx.try_recv() {
                    Ok((i, scan)) => {
                        self.files[i].scan = Some(scan);
                        self.revision += 1;
                    }
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => break,
                }
            }
            self.active = None;
        }
        if let Some((source, output)) = self.export.take() {
            self.saving =
                Some(background(ctx, move || match iksap::trim_copy(&source, &output) {
                    Ok(r) if r.skipped > 0 => format!(
                        "Saved · Pages without TrimBox — {} · {}",
                        r.skipped,
                        output.display()
                    ),
                    Ok(_) => format!("Saved · {}", output.display()),
                    Err(e) => format!("Save failed · {e}"),
                }));
            return;
        }
        // Check a short run without waiting for a UI frame between files.
        let jobs: Vec<_> = self.files.iter().enumerate()
            .filter(|(_, file)| file.scan.is_none()).take(32)
            .map(|(i, file)| (i, file.path.clone())).collect();
        if !jobs.is_empty() {
            let (tx, rx) = mpsc::sync_channel(8);
            self.active = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                for (i, path) in jobs {
                    let scan = std::panic::catch_unwind(|| iksap::inspect(&path).map_err(|e| e.to_string()))
                        .unwrap_or_else(|_| Err("Preflight interrupted".into()));
                    if tx.send((i, scan)).is_err() { return; }
                    ctx.request_repaint();
                }
                drop(tx);
                ctx.request_repaint();
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_queue_continues_without_frames_and_discards_removed_rows() {
        let ctx = Context::default();
        let mut batch = Batch::default();
        batch.add(["tests/print.pdf".into(), "tests/missing.pdf".into()]);
        let _ = ctx.run(Default::default(), |ctx| batch.update(ctx));
        let rx = batch.active.as_ref().unwrap();
        let timeout = std::time::Duration::from_secs(5);
        assert!(rx.recv_timeout(timeout).unwrap().1.is_ok());
        assert!(rx.recv_timeout(timeout).unwrap().1.is_err());
        batch.refresh();
        let _ = ctx.run(Default::default(), |ctx| batch.update(ctx));
        batch.selected = 0;
        batch.remove();
        assert!(batch.active.is_none());
        assert!(batch.files[0].scan.is_none());
    }

    #[test]
    fn drop_mixed_paths_and_export_while_scanning() {
        use eframe::egui::{DroppedFile, RawInput};
        use std::{
            fs,
            time::{Duration, Instant},
        };

        let dir = std::env::temp_dir().join(format!("iksap-drop-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let folder = dir.join("Заказ 123");
        let nested = folder.join("Внутри/Печать");
        fs::create_dir_all(&nested).unwrap();
        let file = folder.join("Макет.pdf");
        fs::copy("tests/print.pdf", &file).unwrap();
        fs::copy("tests/print.pdf", nested.join("Макет.PDF")).unwrap();
        fs::write(folder.join("notes.txt"), "test").unwrap();

        let ctx = Context::default();
        let mut batch = Batch::default();
        let dropped_files = [file.clone(), folder]
            .into_iter()
            .map(|path| DroppedFile { path: Some(path), ..Default::default() })
            .collect();
        let _ = ctx.run(RawInput { dropped_files, ..Default::default() }, |ctx| batch.update(ctx));
        let copy = dir.join("Копия.pdf");
        batch.export = Some((file.clone(), copy.clone()));
        let start = Instant::now();
        while batch.searching() || batch.exporting() || batch.done() < batch.files.len() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
            let _ = ctx.run(RawInput::default(), |ctx| batch.update(ctx));
        }
        assert_eq!(batch.files.len(), 2);
        assert_eq!(batch.files[0].path, file);
        assert!(batch.files.iter().all(|f| matches!(f.scan, Some(Ok(_)))));
        assert!(batch.message.contains("Pages without TrimBox — 1"));
        assert_eq!(iksap::inspect(copy).unwrap().pages.len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn report_rows_and_list_actions() {
        let path = PathBuf::from("tests/print.pdf");
        let mut batch = Batch::default();
        batch.add([path.clone(), path.clone(), PathBuf::from("Cargo.toml")]);
        assert_eq!(batch.files.len(), 1);
        batch.files[0].scan = Some(Ok(iksap::inspect(&path).unwrap()));
        let rows: Vec<_> = batch.files[0].rows().collect();
        assert_eq!(&rows[0][1], "90 × 50 (TrimBox)");
        assert_eq!(&rows[0][2], "3");
        assert_eq!(&rows[0][4], "150–300");
        assert_eq!(&rows[1][4], "No images");
        batch.refresh();
        assert_eq!(batch.done(), 0);
        batch.remove();
        assert!(batch.files.is_empty() && path.exists());
    }
}
