mod artwork;
mod preflight;
mod profile;
mod trim;
mod outline;
pub use outline::outline_copy;
pub use profile::{description as icc_description, names as output_profiles};

pub use trim::{TrimResult, trim_copy, split_pdf};
pub use preflight::Checks;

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
    pub boxes: Vec<PageBox>,
    /// Left, top, right, bottom in displayed orientation.
    pub bleed_mm: Option<[f64; 4]>,
    pub artwork: Result<Artwork>,
}

pub struct PageBox {
    pub name: &'static str,
    /// Left, top, right, bottom relative to the rendered, rotated page.
    pub edges: [f64; 4],
}

fn displayed_box(bounds: [f64; 4], viewport: [f64; 4], turns: usize) -> [f64; 4] {
    let [l, b, r, t] = viewport;
    let [x0, y0, x1, y1] = bounds;
    let mut edges = [(x0-l)/(r-l), (t-y1)/(t-b), (x1-l)/(r-l), (t-y0)/(t-b)];
    for _ in 0..turns {
        let [left, top, right, bottom] = edges;
        edges = [1. - bottom, left, 1. - top, right];
    }
    edges
}

#[derive(Default)]
pub struct Artwork {
    pub images: usize,
    pub ppi: Option<(f64, f64)>,
    pub live_text: bool,
    pub checks: Checks,
}

pub fn inspect(path: impl AsRef<Path>) -> Result<Report> {
    let doc = Document::load(path)?;
    inspect_document(&doc)
}

pub fn inspect_document(doc: &Document) -> Result<Report> {
    analyze(doc, true)
}

/// Explorer needs preflight results for every page, but no viewer geometry or layers.
pub fn inspect_for_explorer(path: &Path) -> Result<Report> {
    analyze(&Document::load(path)?, false)
}

fn analyze(doc: &Document, preview: bool) -> Result<Report> {
    if doc.is_encrypted() {
        return Err("Password required".into());
    }
    let mut pages = Vec::new();
    for id in doc.page_iter() {
        let page = doc.get_dictionary(id)?;
        let mut attrs = vec![page];
        while let Ok(parent) = attrs.last().unwrap().get_deref(b"Parent", &doc) {
            if attrs.len() >= 64 {
                return Err("Page tree too deep".into());
            }
            attrs.push(parent.as_dict()?);
        }
        let inherited = |key: &[u8]| attrs.iter().find_map(|d| d.get_deref(key, &doc).ok());
        let unit = page.get_deref(b"UserUnit", &doc).map_or(Ok(1.), Object::as_float_f64)?;
        let angle = inherited(b"Rotate").map(Object::as_i64).transpose()?.unwrap_or(0);
        if unit <= 0. || angle % 90 != 0 {
            return Err("Invalid page scale or rotation".into());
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
            rect(inherited(size_source.as_bytes()).ok_or("Missing page size")?, mm)?;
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
        // CropBox and MediaBox can be inherited. Production boxes must be explicit.
        let get_box = |name: &str| {
            let obj = match name {
                "MediaBox" | "CropBox" => inherited(name.as_bytes()),
                _ => page.get_deref(name.as_bytes(), &doc).ok(),
            }?;
            rect(obj, mm).ok()
        };
        let mut boxes = Vec::new();
        if preview && let Some(media) = get_box("MediaBox") {
            let crop = get_box("CropBox").unwrap_or(media);
            let viewport = [
                media[0].max(crop[0]), media[1].max(crop[1]),
                media[2].min(crop[2]), media[3].min(crop[3]),
            ];
            if viewport[2] > viewport[0] && viewport[3] > viewport[1] {
                for name in ["MediaBox", "CropBox", "ArtBox", "BleedBox", "TrimBox"] {
                    if let Some(bounds) = get_box(name) {
                        let edges = displayed_box(bounds, viewport, turns);
                        if edges.iter().all(|n| n.is_finite()) {
                            boxes.push(PageBox { name, edges });
                        }
                    }
                }
            }
        }
        pages.push(Page {
            size_mm,
            size_source,
            boxes,
            bleed_mm,
            artwork: artwork::scan(&doc, id, resources, unit),
        });
    }
    if pages.is_empty() {
        return Err("No pages".into());
    }
    Ok(Report { profiles: profile::names(&doc)?, pages })
}

#[test]
fn page_boxes_with_offset_crop_and_rotation() {
    let crop = [10., 20., 210., 120.];
    let trim = [30., 50., 170., 110.];
    for (turns, expected) in [
        [0.1, 0.1, 0.8, 0.7],
        [0.3, 0.1, 0.9, 0.8],
        [0.2, 0.3, 0.9, 0.9],
        [0.1, 0.2, 0.7, 0.9],
    ].into_iter().enumerate() {
        let actual = displayed_box(trim, crop, turns);
        assert!(actual.into_iter().zip(expected).all(|(a,b)| (a-b).abs() < 1e-8));
    }
}

fn rect(obj: &Object, mm: f64) -> Result<[f64; 4]> {
    let [a, b, c, d] = obj.as_array()?.as_slice() else {
        return Err("Invalid page box".into());
    };
    let (a, b, c, d) = (a.as_float_f64()?, b.as_float_f64()?, c.as_float_f64()?, d.as_float_f64()?);
    Ok([a.min(c), b.min(d), a.max(c), b.max(d)].map(|n| n * mm))
}
