use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::{BTreeMap, BTreeSet};

type IccCache = BTreeMap<ObjectId, Option<&'static str>>;

#[derive(Default, Debug)]
pub struct Checks {
    pub colors: BTreeSet<String>,
    pub missing_fonts: BTreeSet<String>,
    pub unknown_font: bool,
    pub max_cmyk: Option<f64>,
    pub min_line_mm: Option<f64>,
    pub rich_black_text: bool,
    pub white_overprint: bool,
    pub overprint: bool,
    pub transparency: bool,
    pub painted: bool,
    pub incomplete: bool,
    pub(crate) icc_cache: IccCache,
}

#[derive(Clone)]
struct Paint {
    space: String,
    cmyk: Option<[f64; 4]>,
}

impl Default for Paint {
    fn default() -> Self {
        Self { space: "Gray".into(), cmyk: None }
    }
}

#[derive(Clone, Default)]
enum Font {
    #[default]
    Unknown,
    Embedded,
    Missing(String),
}

#[derive(Clone, Default)]
pub(super) struct Graphics {
    fill: Paint,
    stroke: Paint,
    font: Font,
    mode: i64,
    width: Option<f64>,
    op_fill: bool,
    op_stroke: bool,
    alpha_fill: bool,
    alpha_stroke: bool,
    mask: bool,
    blend: bool,
}

fn resource<'a>(
    doc: &'a Document,
    res: Option<&'a Dictionary>,
    category: &[u8],
    name: &[u8],
) -> Option<&'a Object> {
    res?.get_deref(category, doc).ok()?.as_dict().ok()?.get_deref(name, doc).ok()
}

// N=3 alone cannot distinguish RGB and Lab. Only inflate each used profile once per page.
fn icc_space(doc: &Document, obj: &Object, cache: &mut IccCache) -> Option<&'static str> {
    let (id, value) = doc.dereference(obj).ok()?;
    let read = || {
        let profile = value.as_stream().ok()?;
        let bytes = profile.get_plain_content_with_limit(16 << 20).ok()?;
        if bytes.get(36..40)? != b"acsp" {
            return None;
        }
        match (profile.dict.get_deref(b"N", doc).ok()?.as_i64().ok()?, bytes.get(16..20)?) {
            (1, b"GRAY") => Some("Gray"),
            (3, b"RGB ") => Some("RGB"),
            (3, b"Lab ") => Some("Lab"),
            (4, b"CMYK") => Some("CMYK"),
            _ => None,
        }
    };
    match id {
        Some(key) => *cache.entry(key).or_insert_with(read),
        None => read(),
    }
}

fn space(
    doc: &Document,
    res: Option<&Dictionary>,
    obj: &Object,
    depth: u8,
    cache: &mut IccCache,
) -> Option<String> {
    if depth > 8 {
        return None;
    }
    let obj = doc.dereference(obj).ok()?.1;
    let items = obj.as_array().map(Vec::as_slice).unwrap_or_default();
    let name = items.first().unwrap_or(obj).as_name().ok()?;
    let arg = || doc.dereference(items.get(1)?).ok().map(|(_, v)| v);
    let value = match name {
        b"DeviceRGB" | b"RGB" | b"CalRGB" => "RGB",
        b"DeviceCMYK" | b"CMYK" => "CMYK",
        b"DeviceGray" | b"G" | b"CalGray" => "Gray",
        b"Lab" => "Lab",
        b"Pattern" => "Pattern",
        b"Indexed" | b"I" => return space(doc, res, arg()?, depth + 1, cache),
        b"ICCBased" => icc_space(doc, items.get(1)?, cache)?,
        b"Separation" | b"DeviceN" => {
            let names = arg()?;
            let channels =
                names.as_array().map(Vec::as_slice).unwrap_or_else(|_| std::slice::from_ref(names));
            let inks = channels
                .iter()
                .map(|v| v.as_name().map(String::from_utf8_lossy))
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            let kind = if name == b"Separation" { "Spot" } else { "DeviceN" };
            return Some(format!("{kind} · {}", inks.join(", ")));
        }
        _ => return space(doc, res, resource(doc, res, b"ColorSpace", name)?, depth + 1, cache),
    };
    Some(value.into())
}

fn font_info(doc: &Document, font: &Object) -> Option<Font> {
    let mut font = doc.dereference(font).ok()?.1.as_dict().ok()?;
    match font.get_deref(b"Subtype", doc).ok()?.as_name().ok()? {
        b"Type0" => {
            let descendants = font.get_deref(b"DescendantFonts", doc).ok()?.as_array().ok()?;
            font = doc.dereference(descendants.first()?).ok()?.1.as_dict().ok()?;
        }
        b"Type3" => {
            font.get_deref(b"CharProcs", doc).ok()?.as_dict().ok()?;
            return Some(Font::Embedded);
        }
        _ => {}
    }
    if font.has(b"FontDescriptor") {
        let d = font.get_deref(b"FontDescriptor", doc).ok()?.as_dict().ok()?;
        for key in ["FontFile", "FontFile2", "FontFile3"] {
            if d.has(key.as_bytes()) {
                let stream = d.get_deref(key.as_bytes(), doc).ok()?.as_stream().ok()?;
                if !stream.content.is_empty() {
                    return Some(Font::Embedded);
                }
                return None;
            }
        }
    }
    let name = font.get_deref(b"BaseFont", doc).ok()?.as_name().ok()?;
    Some(Font::Missing(String::from_utf8_lossy(name).into_owned()))
}

impl Graphics {
    pub fn operator(
        &mut self,
        doc: &Document,
        res: Option<&Dictionary>,
        op: &str,
        args: &[Object],
        checks: &mut Checks,
    ) {
        let stroke = op.starts_with(|c: char| c.is_ascii_uppercase());
        let paint = if stroke { &mut self.stroke } else { &mut self.fill };
        match (op, args) {
            ("rg" | "RG" | "g" | "G" | "k" | "K" | "sc" | "SC" | "scn" | "SCN", _) => {
                match op {
                    "rg" | "RG" => paint.space = "RGB".into(),
                    "g" | "G" => paint.space = "Gray".into(),
                    "k" | "K" => paint.space = "CMYK".into(),
                    _ => {}
                }
                paint.cmyk = None;
                if paint.space == "CMYK" {
                    let mut values = [0.; 4];
                    if args.len() == 4
                        && args.iter().zip(&mut values).all(|(v, dst)| {
                            v.as_float_f64().is_ok_and(|n| {
                                *dst = n;
                                (0.0..=1.0).contains(&n)
                            })
                        })
                    {
                        paint.cmyk = Some(values);
                    } else {
                        checks.incomplete = true;
                    }
                }
            }
            ("cs" | "CS", [name]) => {
                paint.space = space(doc, res, name, 0, &mut checks.icc_cache).unwrap_or_default();
                paint.cmyk = None;
            }
            ("Tf", [Object::Name(name), _]) => {
                self.font = resource(doc, res, b"Font", name)
                    .and_then(|f| font_info(doc, f))
                    .unwrap_or_default();
            }
            ("Tr", [mode]) => self.mode = mode.as_i64().unwrap_or(0),
            ("w", [width]) => self.width = width.as_float_f64().ok(),
            ("gs", [Object::Name(name)]) => {
                let Some(gs) =
                    resource(doc, res, b"ExtGState", name).and_then(|o| o.as_dict().ok())
                else {
                    checks.incomplete = true;
                    return;
                };
                let get = |key| gs.get_deref(key, doc).ok();
                if let Some(v) = get(b"OP").and_then(|v| v.as_bool().ok()) {
                    self.op_stroke = v;
                    self.op_fill = v;
                }
                if let Some(v) = get(b"op").and_then(|v| v.as_bool().ok()) {
                    self.op_fill = v;
                }
                if let Some(v) = get(b"ca").and_then(|v| v.as_float_f64().ok()) {
                    self.alpha_fill = v < 1.;
                }
                if let Some(v) = get(b"CA").and_then(|v| v.as_float_f64().ok()) {
                    self.alpha_stroke = v < 1.;
                }
                if let Some(v) = get(b"LW") {
                    self.width = v.as_float_f64().ok();
                }
                if let Some(v) = get(b"SMask") {
                    self.mask = v.as_name().ok() != Some(b"None");
                }
                if let Some(v) = get(b"BM") {
                    let mode = v.as_array().ok().and_then(|a| a.first()).unwrap_or(v);
                    self.blend = !matches!(mode.as_name(), Ok(b"Normal" | b"Compatible"));
                }
                if let Some(v) = get(b"Font") {
                    self.font = v
                        .as_array()
                        .ok()
                        .and_then(|a| a.first())
                        .and_then(|f| font_info(doc, f))
                        .unwrap_or_default();
                }
            }
            ("sh", [Object::Name(name)]) => {
                let shading = resource(doc, res, b"Shading", name)
                    .and_then(|v| v.as_dict().ok().or_else(|| v.as_stream().ok().map(|s| &s.dict)));
                self.external(doc, res, shading, checks);
            }
            _ => {}
        }
    }

    pub fn external(
        &self,
        doc: &Document,
        res: Option<&Dictionary>,
        dict: Option<&Dictionary>,
        checks: &mut Checks,
    ) {
        if let Some(dict) = dict {
            checks.transparency |= dict
                .get_deref(b"SMask", doc)
                .is_ok_and(|s| s.as_stream().is_ok())
                || dict.get_deref(b"SMaskInData", doc).is_ok_and(|v| v.as_i64().unwrap_or(0) > 0);
            if dict
                .get_deref(b"ImageMask", doc)
                .or_else(|_| dict.get_deref(b"IM", doc))
                .is_ok_and(|v| v.as_bool().unwrap_or(false))
            {
                self.mark(checks, false, false);
                return;
            }
        }
        checks.painted = true;
        checks.transparency |= self.alpha_fill || self.mask || self.blend;
        checks.overprint |= self.op_fill;
        let color = dict
            .and_then(|d| d.get(b"ColorSpace").or_else(|_| d.get(b"CS")).ok())
            .and_then(|v| space(doc, res, v, 0, &mut checks.icc_cache));
        if let Some(s) = color {
            checks.colors.insert(s);
        } else {
            checks.incomplete = true;
        }
    }

    pub fn text(&self, checks: &mut Checks) {
        match &self.font {
            Font::Unknown => checks.unknown_font = true,
            Font::Embedded => {}
            Font::Missing(name) => {
                checks.missing_fonts.insert(name.clone());
            }
        }
        if matches!(self.mode, 0 | 2 | 4 | 6) {
            self.mark(checks, false, true);
        }
        if matches!(self.mode, 1 | 2 | 5 | 6) {
            self.mark(checks, true, true);
        }
    }

    pub fn path(&self, checks: &mut Checks, fill: bool, stroke: bool, scale: f64) {
        if fill {
            self.mark(checks, false, false);
        }
        if stroke {
            self.mark(checks, true, false);
            let width = self.width.unwrap_or(1.) * scale * 25.4 / 72.;
            if width >= 0. && width.is_finite() {
                checks.min_line_mm = Some(checks.min_line_mm.map_or(width, |v| v.min(width)));
            } else {
                checks.incomplete = true;
            }
        }
    }

    fn mark(&self, checks: &mut Checks, stroke: bool, text: bool) {
        let (paint, overprint, alpha) = if stroke {
            (&self.stroke, self.op_stroke, self.alpha_stroke)
        } else {
            (&self.fill, self.op_fill, self.alpha_fill)
        };
        checks.painted = true;
        checks.transparency |= alpha || self.mask || self.blend;
        checks.overprint |= overprint;
        if paint.space.is_empty() || paint.space == "Pattern" {
            checks.incomplete = true;
        }
        if !paint.space.is_empty() && !checks.colors.contains(&paint.space) {
            checks.colors.insert(paint.space.clone());
        }
        if let Some([c, m, y, k]) = paint.cmyk {
            let sum = (c + m + y + k) * 100.;
            checks.max_cmyk = Some(checks.max_cmyk.unwrap_or(0.).max(sum));
            checks.rich_black_text |= text && k >= 1. && c + m + y > 0.;
            checks.white_overprint |= overprint && sum == 0.;
        }
    }
}
