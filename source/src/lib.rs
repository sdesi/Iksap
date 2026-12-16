mod artwork;
mod profile;

use lopdf::{Document, Object};
use std::path::Path;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub struct Report {
    pub profiles: Vec<String>,
    pub pages: Vec<Page>,
}

pub struct Page {
    pub size_mm: [f64; 2],
    pub size_source: &'static str,
    /// Left, top, right, bottom in displayed orientation.
    pub bleed_mm: Option<[f64; 4]>,
    pub artwork: Result<Artwork>,
}

#[derive(Default)]
pub struct Artwork {
    pub ppi: Option<(f64, f64)>,
    pub live_text: bool,
}

pub fn inspect(path: impl AsRef<Path>) -> Result<Report> {
    let doc = Document::load(path)?;
    if doc.is_encrypted() {
        return Err("нужен пароль".into());
    }
    let mut pages = Vec::new();
    for id in doc.page_iter() {
        let page = doc.get_dictionary(id)?;
        let mut attrs = vec![page];
        while let Ok(parent) = attrs.last().unwrap().get_deref(b"Parent", &doc) {
            if attrs.len() >= 64 {
                return Err("слишком глубокое дерево страниц".into());
            }
            attrs.push(parent.as_dict()?);
        }
        let inherited = |key: &[u8]| attrs.iter().find_map(|d| d.get_deref(key, &doc).ok());
        let unit = page.get_deref(b"UserUnit", &doc).map_or(Ok(1.), Object::as_float_f64)?;
        let angle = inherited(b"Rotate").map(Object::as_i64).transpose()?.unwrap_or(0);
        if unit <= 0. || angle % 90 != 0 {
            return Err("некорректный масштаб или поворот страницы".into());
        }
        let turns = (angle.rem_euclid(360) / 90) as usize;
        let size_source = if page.has(b"TrimBox") {
            "TrimBox"
        } else if inherited(b"CropBox").is_some() {
            "CropBox"
        } else {
            "MediaBox"
        };
        let mm = unit * 25.4 / 72.;
        let [l, b, r, t] =
            rect(inherited(size_source.as_bytes()).ok_or("нет размера страницы")?, mm)?;
        let mut size_mm = [r - l, t - b];
        if turns % 2 == 1 {
            size_mm.swap(0, 1);
        }
        let bleed_mm = if page.has(b"TrimBox") && page.has(b"BleedBox") {
            let [x, y, u, v] = rect(page.get_deref(b"BleedBox", &doc)?, mm)?;
            let mut edges = [l - x, v - t, u - r, b - y];
            edges.rotate_right(turns);
            Some(edges)
        } else {
            None
        };
        let resources = inherited(b"Resources").and_then(|o| o.as_dict().ok());
        pages.push(Page {
            size_mm,
            size_source,
            bleed_mm,
            artwork: artwork::scan(&doc, id, resources, unit),
        });
    }
    if pages.is_empty() {
        return Err("нет страниц".into());
    }
    Ok(Report { profiles: profile::names(&doc)?, pages })
}

fn rect(obj: &Object, mm: f64) -> Result<[f64; 4]> {
    let [a, b, c, d] = obj.as_array()?.as_slice() else {
        return Err("некорректная рамка".into());
    };
    let (a, b, c, d) = (a.as_float_f64()?, b.as_float_f64()?, c.as_float_f64()?, d.as_float_f64()?);
    Ok([a.min(c), b.min(d), a.max(c), b.max(d)].map(|n| n * mm))
}
