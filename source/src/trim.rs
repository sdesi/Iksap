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

pub fn split_pdf(source: &Path) -> Result<usize> {
    let doc = Document::load(source)?;
    if doc.is_encrypted() {
        return Err("Password-protected PDF".into());
    }
    let pages: Vec<_> = doc.get_pages().into_keys().collect();
    if pages.len() < 2 {
        return Err("This PDF has fewer than two pages".into());
    }
    let stem = source.file_stem().ok_or("Missing PDF name")?;
    let mut paths = Vec::new();
    for i in &pages {
        let mut name = stem.to_owned();
        name.push(format!("_{i:02}.pdf"));
        let path = source.with_file_name(&name);
        if path.try_exists()? {
            return Err(format!("Already exists: {}", name.to_string_lossy()).into());
        }
        paths.push(path);
    }
    for (index, path) in paths.iter().enumerate() {
        let mut single = doc.clone();
        let remove: Vec<_> = pages.iter().copied().filter(|n| *n != pages[index]).collect();
        single.delete_pages(&remove);
        single.prune_objects();
        if let Err(e) = write_new(&mut single, path) {
            return Err(format!("{index} pages saved · {e}").into());
        }
    }
    Ok(paths.len())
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

    write_new(&mut doc, output)?;
    Ok(result)
}

pub(crate) fn write_new(doc: &mut Document, output: &Path) -> Result<()> {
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_preserves_pages_and_prevents_overwrite() {
        let dir = std::env::temp_dir().join(format!("iksap-split-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let input = dir.join("Печать.pdf");
        fs::copy("tests/print.pdf", &input).unwrap();
        let original = crate::inspect(&input).unwrap();
        let second = dir.join("Печать_02.pdf");
        fs::write(&second, b"existing").unwrap();
        assert!(split_pdf(&input).is_err());
        assert_eq!(fs::read(&second).unwrap(), b"existing");
        assert!(!dir.join("Печать_01.pdf").exists());
        fs::remove_file(second).unwrap();
        assert_eq!(split_pdf(&input).unwrap(), 2);
        for (i,p) in original.pages.iter().enumerate() {
            let path = dir.join(format!("Печать_{:02}.pdf", i+1));
            let part = crate::inspect(path).unwrap();
            assert_eq!(part.pages.len(),1);
            assert_eq!(part.profiles,original.profiles);
            assert_eq!(part.pages[0].size_mm,p.size_mm);
            assert_eq!(part.pages[0].bleed_mm,p.bleed_mm);
            assert_eq!(part.pages[0].artwork.as_ref().unwrap().images,p.artwork.as_ref().unwrap().images);
        }
        assert_eq!(fs::read(input).unwrap(), fs::read("tests/print.pdf").unwrap());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn trim_preserves_artwork_unmarked_pages_and_existing_files() {
        let dir = std::env::temp_dir().join(format!("iksap-copy-{}", std::process::id()));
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
        let dir = std::env::temp_dir().join(format!("iksap-rotate-{}", std::process::id()));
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
