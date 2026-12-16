use eframe::egui::Context;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
};
use trimbox::Report;

pub type Scan = Result<Report, String>;

pub struct File {
    pub path: PathBuf,
    pub scan: Option<Scan>,
}

impl File {
    pub fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
    pub fn rows(&self) -> Vec<[String; 6]> {
        let single = |s: String| {
            vec![[s, String::new(), String::new(), String::new(), String::new(), String::new()]]
        };
        let report = match &self.scan {
            None => return single("В очереди".into()),
            Some(Err(e)) => return single(format!("Ошибка — {e}")),
            Some(Ok(r)) => r,
        };
        let profile = if report.profiles.is_empty() {
            "Не указан".into()
        } else {
            report.profiles.join(", ")
        };
        report
            .pages
            .iter()
            .enumerate()
            .map(|(i, p)| {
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
                    None => "Неизвестны".into(),
                };
                let (ppi, text) = match &p.artwork {
                    Ok(a) => (
                        match a.ppi {
                            None => "Нет растра".into(),
                            Some((lo, hi)) if lo.round() == hi.round() => format!("{lo:.0}"),
                            Some((lo, hi)) => format!("{lo:.0}–{hi:.0}"),
                        },
                        if a.live_text { "Есть" } else { "Нет" }.into(),
                    ),
                    Err(e) => (format!("Ошибка — {e}"), "Неизвестно".into()),
                };
                [(i + 1).to_string(), size, bleed, profile.clone(), ppi, text]
            })
            .collect()
    }
}

pub fn mm(n: f64) -> String {
    format!("{n:.2}").trim_end_matches('0').trim_end_matches('.').to_owned()
}

pub const HEAD: [&str; 7] =
    ["Файл", "Стр.", "Размер, мм", "Вылеты, мм", "Профиль", "PPI", "Живой текст"];

#[derive(Default)]
pub struct Batch {
    pub files: Vec<File>,
    pub selected: usize,
    pub message: String,
    active: Option<(PathBuf, Receiver<Scan>)>,
}

impl Batch {
    pub fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.message.clear();
        let before = self.files.len();
        for path in paths {
            if path.is_dir() {
                match std::fs::read_dir(path) {
                    Ok(dir) => {
                        let mut list: Vec<_> =
                            dir.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
                        list.sort();
                        for p in list {
                            self.push(p);
                        }
                    }
                    Err(e) => self.message = e.to_string(),
                }
            } else {
                self.push(path);
            }
        }
        if self.files.len() > before {
            self.selected = before;
        } else if self.message.is_empty() {
            self.message = "Новых PDF нет".into();
        }
    }
    fn push(&mut self, path: PathBuf) {
        if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
            && !self.files.iter().any(|f| f.path == path)
        {
            self.files.push(File { path, scan: None });
        }
    }
    pub fn pick(&mut self) {
        if let Some(paths) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).pick_files() {
            self.add(paths);
        }
    }
    pub fn folder(&mut self) {
        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
            self.add([dir]);
        }
    }
    pub fn refresh(&mut self) {
        for file in &mut self.files {
            file.scan = None;
        }
        self.message.clear();
    }
    pub fn remove(&mut self) {
        if self.selected < self.files.len() {
            self.files.remove(self.selected);
            self.selected = self.selected.min(self.files.len().saturating_sub(1));
        }
        self.message.clear();
    }
    pub fn clear(&mut self) {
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
        self.message = "Таблица скопирована".into();
    }
    pub fn done(&self) -> usize {
        self.files.iter().filter(|f| f.scan.is_some()).count()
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
        if let Some((path, rx)) = &self.active {
            let scan = match rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("Проверка прервана".into()),
            };
            if let Some(f) = self.files.iter_mut().find(|f| &f.path == path) {
                f.scan = Some(scan);
            }
            self.active = None;
        }
        if let Some(file) = self.files.iter().find(|f| f.scan.is_none()) {
            let (tx, rx) = mpsc::channel();
            let path = file.path.clone();
            self.active = Some((path.clone(), rx));
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let scan =
                    std::panic::catch_unwind(|| trimbox::inspect(path).map_err(|e| e.to_string()))
                        .unwrap_or_else(|_| Err("Ошибка разбора PDF".into()));
                let _ = tx.send(scan);
                ctx.request_repaint();
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_rows_and_list_actions() {
        let path = PathBuf::from("tests/print.pdf");
        let mut batch = Batch::default();
        batch.add([path.clone(), path.clone(), PathBuf::from("Cargo.toml")]);
        assert_eq!(batch.files.len(), 1);
        batch.files[0].scan = Some(Ok(trimbox::inspect(&path).unwrap()));
        let rows = batch.files[0].rows();
        assert_eq!(&rows[0][1], "90 × 50 (TrimBox)");
        assert_eq!(&rows[0][2], "3");
        assert_eq!(&rows[0][4], "150–300");
        assert_eq!(&rows[1][4], "Нет растра");
        batch.refresh();
        assert_eq!(batch.done(), 0);
        batch.remove();
        assert!(batch.files.is_empty() && path.exists());
    }
}
