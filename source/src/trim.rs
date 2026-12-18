use crate::{Result, rect};
use lopdf::Document;
use std::{
    fs::{self, File},
    io::{BufWriter, ErrorKind, Write},
    path::Path,
};

pub struct TrimResult {
    pub trimmed: usize,
    pub skipped: usize,
}

/// Создаёт новую копию без перерисовки содержимого страниц.
pub fn trim_copy(input: &Path, output: &Path) -> Result<TrimResult> {
    if input == output {
        return Err("Choose another name for the copy".into());
    }
    let mut doc = Document::load(input)?;
    if doc.is_encrypted() {
        return Err("Password-protected PDF".into());
    }
    let mut result = TrimResult { trimmed: 0, skipped: 0 };
    for (number, id) in doc.get_pages() {
        let page = doc.get_dictionary(id)?;
        if !page.has(b"TrimBox") {
            result.skipped += 1;
            continue;
        }
        let trim = page.get_deref(b"TrimBox", &doc)?;
        let [left, bottom, right, top] = rect(trim, 1.)?;
        if !(left < right && bottom < top) {
            return Err(format!("Page {number} — empty TrimBox").into());
        }
        // Рамки заданы в одной системе координат PDF, в том числе при Rotate и UserUnit.
        let trim = trim.clone();
        let page = doc.get_dictionary_mut(id)?;
        page.set("MediaBox", trim.clone());
        page.set("CropBox", trim.clone());
        page.set("BleedBox", trim);
        result.trimmed += 1;
    }
    if result.trimmed == 0 {
        return Err("No pages with a TrimBox".into());
    }

    // create_new не даст перезаписать оригинал даже через другое имя или ссылку.
    let target = File::create_new(output).map_err(|err| match err.kind() {
        ErrorKind::AlreadyExists => "File already exists. Choose another name".to_string(),
        _ => err.to_string(),
    })?;
    let mut writer = BufWriter::new(target);
    if let Err(err) = doc.save_to(&mut writer).and_then(|_| writer.flush()) {
        drop(writer);
        let _ = fs::remove_file(output);
        return Err(err.into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_preserves_artwork_unmarked_pages_and_existing_files() {
        let dir = std::env::temp_dir().join(format!("trimbox-copy-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let input = dir.join("Оригинал.pdf");
        let output = dir.join("Копия.pdf");
        let bytes = fs::read("tests/print.pdf").unwrap();
        fs::write(&input, &bytes).unwrap();
        let result = trim_copy(&input, &output).unwrap();
        assert_eq!((result.trimmed, result.skipped), (1, 1));
        assert!(trim_copy(&input, &input).is_err());
        assert!(trim_copy(&output, &input).is_err());
        assert_eq!(fs::read(&input).unwrap(), bytes);

        let doc = Document::load(&output).unwrap();
        let page = doc.get_dictionary(doc.get_pages()[&1]).unwrap();
        let bounds = |key: &[u8]| rect(page.get_deref(key, &doc).unwrap(), 1.).unwrap();
        for key in ["MediaBox", "CropBox", "BleedBox"] {
            assert_eq!(bounds(key.as_bytes()), bounds(b"TrimBox"));
        }
        let report = crate::inspect(&output).unwrap();
        assert_eq!(report.profiles, ["sRGB built-in (Custom)"]);
        assert_eq!(report.pages.len(), 2);
        assert_eq!(report.pages[0].size_mm.map(f64::round), [90., 50.]);
        assert_eq!(report.pages[0].bleed_mm, Some([0.; 4]));
        let art = report.pages[0].artwork.as_ref().unwrap();
        assert!(art.live_text);
        assert_eq!(art.ppi, Some((150., 300.)));
        assert_eq!(report.pages[1].size_source, "MediaBox");
        assert_eq!(report.pages[1].size_mm.map(f64::round), [70., 110.]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn trim_rotated_page_and_reject_missing_or_empty_boxes() {
        let dir = std::env::temp_dir().join(format!("trimbox-rotate-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let input = dir.join("in.pdf");
        let output = dir.join("out.pdf");
        let mut doc = Document::load("tests/print.pdf").unwrap();
        let pages = doc.get_pages();
        let set_trim = |doc: &mut Document, top: i32| {
            let bounds = vec![10.into(), 20.into(), 154.into(), top.into()];
            let id = doc.add_object(lopdf::Object::Array(bounds));
            doc.get_dictionary_mut(pages[&2]).unwrap().set("TrimBox", id);
        };
        set_trim(&mut doc, 20);
        doc.save(&input).unwrap();
        assert!(trim_copy(&input, &output).is_err());
        assert!(!output.exists());
        set_trim(&mut doc, 92);
        doc.save(&input).unwrap();
        let result = trim_copy(&input, &output).unwrap();
        assert_eq!((result.trimmed, result.skipped), (2, 0));
        let report = crate::inspect(&output).unwrap();
        assert_eq!(report.pages[1].size_mm.map(f64::round), [25., 51.]);
        assert_eq!(report.pages[1].bleed_mm, Some([0.; 4]));

        for id in pages.values() {
            doc.get_dictionary_mut(*id).unwrap().remove(b"TrimBox");
        }
        doc.save(&input).unwrap();
        let missing = dir.join("missing.pdf");
        assert!(trim_copy(&input, &missing).is_err());
        assert!(!missing.exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
