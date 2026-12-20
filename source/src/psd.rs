//! PSD/PSB metadata only. Seek over pixels and never follow external file links.
use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    ops::Range,
    path::Path,
};

type Result<T> = io::Result<T>;
type Span = Range<u64>;
type Pair = [f64; 2];
type Matrix = [Pair; 2];

pub struct Document {
    pub ppi: Option<Pair>,
    pub layers: Vec<Layer>,
    pub partial: bool,
}
pub struct Layer {
    pub depth: usize,
    pub name: String,
    pub kind: &'static str,
    pub ppi: Option<Pair>,
    pub hidden: bool,
}
pub fn density([x, y]: Pair) -> String {
    let n = |v: f64| {
        if v < 0.5 {
            "<1".into()
        } else {
            format!("{v:.0}")
        }
    };
    if x.round() == y.round() {
        n(x)
    } else {
        format!("{}×{}", n(x), n(y))
    }
}

#[derive(Default)]
struct Placed {
    id: String,
    size: Pair,
    quad: Option<[f64; 8]>,
    vector: bool,
    warped: bool,
    custom: bool,
    regular_mesh: bool,
}
impl Placed {
    // The columns map one pixel along each source axis to inches in the root document.
    fn matrix(&self, parent: Matrix) -> Option<Matrix> {
        let [x, y, a, b, c, d, e, f] = self.quad?;
        let [w, h] = self.size;
        if self.warped
            || (self.custom && !self.regular_mesh)
            || self.vector
            || !(w > 0. && h > 0.)
            || (c - a - e + x).abs() > 0.01
            || (d - b - f + y).abs() > 0.01
        {
            return None;
        }
        let axis =
            |u: f64, v: f64, n: f64| [0, 1].map(|i| (u * parent[0][i] + v * parent[1][i]) / n);
        Some([axis(a - x, b - y, w), axis(e - x, f - y, h)])
    }
}
fn ppi(m: Matrix) -> Option<Pair> {
    let p = m.map(|[x, y]| 1. / x.hypot(y));
    p.iter().all(|v| v.is_finite() && *v > 0.).then_some(p)
}

#[derive(Default)]
struct Record {
    name: String,
    kind: &'static str,
    hidden: bool,
    section: u32,
    placed: Option<Placed>,
}
#[derive(Default)]
struct FileInfo {
    size: Pair,
    dpi: Option<Pair>,
    records: Vec<Record>,
    embedded: HashMap<String, Span>,
    partial: bool,
}
struct Parser {
    input: BufReader<File>,
    end: u64,
    budget: usize,
}
fn bad() -> io::Error {
    io::ErrorKind::InvalidData.into()
}
impl Parser {
    fn pos(&mut self) -> Result<u64> {
        self.input.stream_position()
    }
    fn seek(&mut self, pos: u64) -> Result<()> {
        if pos > self.end {
            return Err(bad());
        }
        self.input.seek(SeekFrom::Start(pos))?;
        Ok(())
    }
    fn skip(&mut self, n: u64) -> Result<()> {
        let pos = self.pos()?;
        if n > self.end.saturating_sub(pos) {
            return Err(bad());
        }
        self.input.seek_relative(n as i64)
    }
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        if N as u64 > self.end.saturating_sub(self.pos()?) {
            return Err(bad());
        }
        self.budget = self.budget.checked_sub(N).ok_or_else(bad)?;
        let mut b = [0; N];
        self.input.read_exact(&mut b)?;
        Ok(b)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.bytes::<1>()?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.bytes()?))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.bytes()?))
    }
    fn length(&mut self, big: bool) -> Result<u64> {
        if big {
            Ok(u64::from_be_bytes(self.bytes()?))
        } else {
            Ok(self.u32()? as u64)
        }
    }
    fn double(&mut self) -> Result<f64> {
        Ok(f64::from_be_bytes(self.bytes()?))
    }
    fn section(&mut self, big: bool) -> Result<Span> {
        let len = self.length(big)?;
        let start = self.pos()?;
        if len > self.end.saturating_sub(start) {
            return Err(bad());
        }
        Ok(start..start + len)
    }
    fn within<T>(&mut self, span: Span, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if span.end > self.end || span.start > span.end {
            return Err(bad());
        }
        self.seek(span.start)?;
        let prev = std::mem::replace(&mut self.end, span.end);
        let result = f(self);
        self.end = prev;
        self.seek(span.end)?;
        result
    }
    fn pascal(&mut self, alignment: u64) -> Result<String> {
        let n = self.byte()? as u64;
        let mut bytes = vec![0; n as usize];
        if n > self.end.saturating_sub(self.pos()?) {
            return Err(bad());
        }
        self.input.read_exact(&mut bytes)?;
        self.skip((n + 1).next_multiple_of(alignment) - n - 1)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
    fn unicode(&mut self) -> Result<String> {
        let n = self.u32()?;
        let mut chars = Vec::new();
        for _ in 0..n.min(512) {
            chars.push(self.u16()?)
        }
        self.skip(n.saturating_sub(512) as u64 * 2)?;
        Ok(String::from_utf16_lossy(&chars)
            .trim_end_matches('\0')
            .replace(['\n', '\r', '\t'], " "))
    }
    fn key(&mut self) -> Result<Vec<u8>> {
        let n = self.u32()?;
        if n == 0 {
            return Ok(self.bytes::<4>()?.to_vec());
        }
        if n > 256 {
            return Err(bad());
        }
        (0..n).map(|_| self.byte()).collect()
    }
    // Parse Photoshop ActionDescriptors by type. Unrelated nested keys must not override Sz or Trnf.
    fn descriptor(&mut self, p: &mut Placed, scope: &[u8], depth: u8) -> Result<()> {
        self.unicode()?;
        self.key()?;
        for _ in 0..self.u32()? {
            let key = self.key()?;
            self.value(p, scope, &key, depth)?;
        }
        Ok(())
    }
    fn value(&mut self, p: &mut Placed, scope: &[u8], key: &[u8], depth: u8) -> Result<()> {
        if depth > 20 {
            return Err(bad());
        }
        let root = depth == 0;
        match &self.bytes::<4>()? {
            b"Objc" | b"GlbO" => self.descriptor(p, key, depth + 1)?,
            b"VlLs" => {
                let n = self.u32()?;
                if root && n == 8 && matches!(key, b"Trnf" | b"nonAffineTransform") {
                    let mut q = [0.; 8];
                    for v in &mut q {
                        if self.bytes::<4>()? != *b"doub" {
                            return Err(bad());
                        }
                        *v = self.double()?;
                    }
                    if key == b"nonAffineTransform" || p.quad.is_none() {
                        p.quad = Some(q)
                    }
                } else {
                    for _ in 0..n {
                        self.value(p, b"", b"", depth + 1)?
                    }
                }
            }
            b"TEXT" => {
                let v = self.unicode()?;
                if root && key == b"Idnt" {
                    p.id = v
                }
            }
            b"long" => {
                let v = self.u32()?;
                if root && key == b"Type" {
                    p.vector = v == 1
                }
            }
            b"enum" => {
                self.key()?;
                let s = self.key()?;
                if key == b"warpStyle" {
                    p.custom = s == b"warpCustom";
                    p.warped = !p.custom && s != b"warpNone";
                }
            }
            b"ObAr" => {
                self.skip(4)?;
                self.unicode()?;
                self.key()?;
                let mut axes = 0;
                for _ in 0..self.u32()? {
                    let axis = self.key()?;
                    self.skip(8)?;
                    let count = self.u32()?;
                    if key == b"meshPoints"
                        && count == 16
                        && matches!(axis.as_slice(), b"Hrzn" | b"Vrtc")
                    {
                        // Photoshop can store a custom envelope even for an undistorted grid.
                        let mut v = [0.; 16];
                        for item in &mut v {
                            *item = self.double()?;
                        }
                        let horizontal = axis == b"Hrzn";
                        let step = (v[15] - v[0]) / 3.;
                        if step > 0.
                            && v.iter().enumerate().all(|(i, x)| {
                                let index = if horizontal { i % 4 } else { i / 4 };
                                (x - v[0] - step * index as f64).abs() < 0.001
                            })
                        {
                            axes |= if horizontal { 1 } else { 2 }
                        }
                    } else {
                        self.skip(count as u64 * 8)?;
                    }
                }
                if key == b"meshPoints" {
                    p.regular_mesh = axes == 3;
                }
            }
            b"doub" => {
                let v = self.double()?;
                if scope == b"Sz  " {
                    if key == b"Wdth" {
                        p.size[0] = v
                    }
                    if key == b"Hght" {
                        p.size[1] = v
                    }
                }
            }
            b"UntF" => self.skip(12)?,
            b"UnFl" | b"comp" => self.skip(8)?,
            b"bool" => self.skip(1)?,
            b"tdta" | b"alis" | b"Pth " => {
                let n = self.u32()?;
                self.skip(n as u64)?
            }
            b"type" | b"GlbC" => {
                self.unicode()?;
                self.key()?;
            }
            _ => return Err(bad()),
        }
        Ok(())
    }
    fn resource_dpi(&mut self) -> Result<Option<Pair>> {
        while self.pos()? + 12 <= self.end && self.bytes::<4>()? == *b"8BIM" {
            let id = self.u16()?;
            self.pascal(2)?;
            let data = self.section(false)?;
            if id == 1005 && data.end - data.start >= 16 {
                let x = self.u32()?;
                self.skip(4)?;
                let y = self.u32()?;
                if x > 0 && y > 0 {
                    return Ok(Some([x, y].map(|v| v as f64 / 65536.)));
                }
            }
            self.seek(data.end)?;
            self.skip((data.end - data.start) % 2)?;
        }
        Ok(None)
    }
    fn block(&mut self, big: bool) -> Result<([u8; 4], Span)> {
        if !matches!(&self.bytes::<4>()?, b"8BIM" | b"8B64") {
            return Err(bad());
        }
        let tag = self.bytes()?;
        let large = big
            && matches!(
                &tag,
                b"LMsk"
                    | b"Lr16"
                    | b"Lr32"
                    | b"Layr"
                    | b"Mt16"
                    | b"Mt32"
                    | b"Mtrn"
                    | b"Alph"
                    | b"FMsk"
                    | b"lnk2"
                    | b"FEid"
                    | b"FXid"
                    | b"PxSD"
            );
        Ok((tag, self.section(large)?))
    }
    fn extra(&mut self, rec: &mut Record, big: bool) -> Result<()> {
        for _ in 0..2 {
            let span = self.section(false)?;
            self.seek(span.end)?
        }
        rec.name = self.pascal(4)?;
        while self.pos()? + 12 <= self.end {
            // Some writers count padding in the tag size, others store it after the tag.
            let pos = self.pos()?;
            let mut pad = 0;
            while pad < 3 && self.byte()? == 0 {
                pad += 1;
            }
            if pos + pad + 12 > self.end {
                break;
            }
            self.seek(pos + pad)?;
            let (tag, data) = self.block(big)?;
            self.within(data, |s| {
                match &tag {
                    b"luni" => rec.name = s.unicode()?,
                    b"lsct" | b"lsdk" => rec.section = s.u32()?,
                    b"TySh" | b"tySh" => rec.kind = "Text",
                    b"vscg" | b"vstk" | b"vogk" => rec.kind = "Vector",
                    b"SoCo" | b"GdFl" | b"PtFl" => rec.kind = "Fill",
                    b"levl" | b"curv" | b"brit" | b"hue2" | b"blnc" | b"vibA" | b"expA"
                    | b"selc" | b"mixr" | b"grdm" | b"blwh" | b"phfl" | b"nvrt" | b"post"
                    | b"thrs" | b"clrL" => rec.kind = "Adjustment",
                    b"PlLd" | b"plLd" if rec.placed.is_none() => {
                        let p = rec.placed.get_or_insert_with(Default::default);
                        s.skip(8)?;
                        p.id = s.pascal(1)?;
                        s.skip(12)?;
                        p.vector = s.u32()? == 1;
                        let mut q = [0.; 8];
                        for v in &mut q {
                            *v = s.double()?
                        }
                        p.quad = Some(q);
                    }
                    b"SoLd" | b"SoLE" => {
                        let p = rec.placed.get_or_insert_with(Default::default);
                        s.skip(12)?;
                        s.descriptor(p, b"", 0)?;
                    }
                    _ => {}
                }
                Ok(())
            })?;
        }
        Ok(())
    }
    fn layers(&mut self, doc: &mut FileInfo, big: bool) -> Result<()> {
        if self.pos()? == self.end {
            return Ok(());
        }
        let count = (self.u16()? as i16).unsigned_abs();
        if count > 10000 {
            return Err(bad());
        }
        for _ in 0..count {
            let mut r = Record::default();
            self.skip(16)?;
            let channels = self.u16()?;
            self.skip(channels as u64 * if big { 10 } else { 6 } + 10)?;
            r.hidden = self.byte()? & 2 != 0;
            self.skip(1)?;
            let data = self.section(false)?;
            if self.within(data, |s| s.extra(&mut r, big)).is_err() {
                doc.partial = true;
            }
            doc.records.push(r);
        }
        Ok(())
    }
    fn links(&mut self, doc: &mut FileInfo) -> Result<()> {
        while self.pos()? + 8 <= self.end {
            let span = self.section(true)?;
            let pad = (span.end - span.start).next_multiple_of(4) - (span.end - span.start);
            self.within(span, |s| {
                if s.bytes::<4>()? != *b"liFD" {
                    return Ok(());
                }
                s.skip(4)?;
                let id = s.pascal(1)?;
                s.unicode()?;
                s.skip(8)?;
                let length = s.length(true)?;
                if s.byte()? != 0 {
                    s.skip(4)?;
                    s.descriptor(&mut Placed::default(), b"", 0)?;
                }
                let pos = s.pos()?;
                if length >= 26 && length <= s.end - pos && s.bytes::<4>()? == *b"8BPS" {
                    doc.embedded.insert(id, pos..pos + length);
                }
                Ok(())
            })?;
            if self.pos()? == self.end {
                break;
            }
            self.skip(pad)?;
        }
        Ok(())
    }
    fn document(&mut self) -> Result<FileInfo> {
        if self.bytes::<4>()? != *b"8BPS" {
            return Err(bad());
        }
        let big = match self.u16()? {
            1 => false,
            2 => true,
            _ => return Err(bad()),
        };
        self.skip(8)?;
        let h = self.u32()?;
        let w = self.u32()?;
        if w == 0 || h == 0 || w.max(h) > 300000 {
            return Err(bad());
        }
        let mut doc = FileInfo {
            size: [w as f64, h as f64],
            ..Default::default()
        };
        self.skip(4)?;
        let colors = self.section(false)?;
        self.seek(colors.end)?;
        let resources = self.section(false)?;
        doc.dpi = self
            .within(resources, Self::resource_dpi)
            .unwrap_or_default();
        let layers = self.section(big)?;
        if layers.is_empty() {
            return Ok(doc);
        }
        let result = self.within(layers, |s| {
            let main = s.section(big)?;
            s.within(main, |s| s.layers(&mut doc, big))?;
            if s.pos()? + 4 > s.end {
                return Ok(());
            }
            let mask = s.section(false)?;
            s.seek(mask.end)?;
            while s.pos()? + 12 <= s.end {
                let (tag, data) = s.block(big)?;
                let pad = (data.end - data.start).next_multiple_of(4) - (data.end - data.start);
                let read = s.within(data, |s| match &tag {
                    b"Layr" | b"Lr16" | b"Lr32" if doc.records.is_empty() => {
                        s.layers(&mut doc, big)
                    }
                    b"lnk2" | b"lnkD" | b"lnk3" => s.links(&mut doc),
                    _ => Ok(()),
                });
                if read.is_err() {
                    doc.partial = true
                }
                if s.pos()? == s.end {
                    break;
                }
                s.skip(pad)?;
            }
            Ok(())
        });
        doc.partial |= result.is_err();
        Ok(doc)
    }
    fn collect(
        &mut self,
        doc: FileInfo,
        out: &mut Document,
        matrix: Option<Matrix>,
        depth: usize,
        hidden: bool,
    ) {
        out.partial |= doc.partial;
        let mut groups = Vec::new();
        if doc.records.is_empty() && !doc.partial {
            out.layers.push(Layer {
                depth,
                name: "Background".into(),
                kind: "Pixels",
                ppi: matrix.and_then(ppi),
                hidden,
            });
        }
        for r in doc.records.into_iter().rev() {
            if out.layers.len() >= 10000 {
                out.partial = true;
                break;
            }
            match r.section {
                1 | 2 => {
                    groups.push(r.hidden);
                    continue;
                }
                3 => {
                    groups.pop();
                    continue;
                }
                _ => {}
            }
            let hidden = hidden || r.hidden || groups.contains(&true);
            let name = if r.name.is_empty() {
                format!("Layer {}", out.layers.len() + 1)
            } else {
                r.name
            };
            if let Some(mut p) = r.placed {
                let mut nested = None;
                if let Some(span) = doc.embedded.get(&p.id) {
                    if depth < 12 && self.budget > 0 {
                        nested = self.within(span.clone(), Self::document).ok();
                    }
                    if let Some(child) = &nested {
                        p.size = child.size
                    } else {
                        out.partial = true
                    }
                }
                let m = matrix.and_then(|m| p.matrix(m));
                let kind = if p.vector {
                    "Vector"
                } else if nested.is_some() {
                    "PSD"
                } else {
                    "Smart"
                };
                out.layers.push(Layer {
                    depth,
                    name,
                    kind,
                    ppi: m.and_then(ppi),
                    hidden,
                });
                if let Some(child) = nested {
                    self.collect(child, out, m, depth + 1, hidden)
                }
            } else {
                let kind = if r.kind.is_empty() { "Pixels" } else { r.kind };
                let density = if kind == "Pixels" {
                    matrix.and_then(ppi)
                } else {
                    None
                };
                out.layers.push(Layer {
                    depth,
                    name,
                    kind,
                    ppi: density,
                    hidden,
                });
            }
        }
    }
}

pub fn inspect(path: &Path) -> Document {
    fn parse(path: &Path) -> Result<Document> {
        let file = File::open(path)?;
        let mut parser = Parser {
            end: file.metadata()?.len(),
            input: BufReader::new(file),
            budget: 16 << 20,
        };
        let doc = parser.document()?;
        let mut out = Document {
            ppi: doc.dpi,
            layers: vec![],
            partial: false,
        };
        let matrix = doc.dpi.map(|[x, y]| [[1. / x, 0.], [0., 1. / y]]);
        parser.collect(doc, &mut out, matrix, 0, false);
        Ok(out)
    }
    parse(path).unwrap_or(Document {
        ppi: None,
        layers: vec![],
        partial: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_objects_use_final_print_size() {
        // ag-psd fixture. A 300 PPI canvas contains a 2x object and a 0.5x object inside it.
        let doc = inspect(Path::new("tests/layers.psd.fixture"));
        assert_eq!(doc.ppi, Some([300., 300.]));
        assert!(!doc.partial);
        assert_eq!(doc.layers.len(), 6);
        for (layer, (depth, value)) in doc.layers.iter().zip([
            (0, 150.),
            (1, 300.),
            (2, 300.),
            (1, 150.),
            (0, 300.),
            (0, 300.),
        ]) {
            assert_eq!(layer.depth, depth);
            assert_eq!(layer.ppi, Some([value, value]));
        }
        assert_eq!(doc.layers[2].name, "Inner");
        assert!(doc.layers[4].hidden);
        assert!(!doc.layers[5].hidden);
    }

    #[test]
    fn nested_rotation_scales_each_axis_and_perspective_has_no_single_ppi() {
        let root = [[1. / 300., 0.], [0., 1. / 300.]];
        let mut p = Placed {
            size: [100., 100.],
            quad: Some([10., 10., 210., 10., 210., 60., 10., 60.]),
            ..Default::default()
        };
        let outer = p.matrix(root).unwrap();
        assert_eq!(density(ppi(outer).unwrap()), "150×600");
        p.quad = Some([50., 0., 50., 50., 0., 50., 0., 0.]);
        assert_eq!(density(ppi(p.matrix(outer).unwrap()).unwrap()), "1200×300");
        p.quad = Some([0., 0., 100., 0., 120., 100., 0., 100.]);
        assert!(p.matrix(root).is_none());
    }
}
