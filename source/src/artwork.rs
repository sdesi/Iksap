use crate::{Artwork, Result};
use lopdf::{Dictionary, Document, Object, ObjectId, content::Content};

// Only the two basis vectors affect resolution. Translation is irrelevant.
#[derive(Clone, Copy)]
struct Scale(f64, f64, f64, f64);

impl Scale {
    fn concat(self, matrix: &[Object]) -> Result<Self> {
        let [a, b, c, d, _, _] = matrix else {
            return Err("некорректная матрица".into());
        };
        let (a, b, c, d) =
            (a.as_float_f64()?, b.as_float_f64()?, c.as_float_f64()?, d.as_float_f64()?);
        let Self(x, y, u, v) = self;
        Ok(Self(x * a + u * b, y * a + v * b, x * c + u * d, y * c + v * d))
    }
}

pub fn scan(
    doc: &Document,
    id: ObjectId,
    resources: Option<&Dictionary>,
    unit: f64,
) -> Result<Artwork> {
    let mut art = Artwork::default();
    let data = doc.get_page_content_with_limit(id, 64 << 20)?;
    art.visit(doc, &data, resources, Scale(unit, 0., 0., unit), 0)?;
    Ok(art)
}

fn has_text(obj: &Object) -> bool {
    match obj {
        Object::String(s, _) => !s.is_empty(),
        Object::Array(items) => items.iter().any(has_text),
        _ => false,
    }
}

impl Artwork {
    fn visit(
        &mut self,
        doc: &Document,
        bytes: &[u8],
        resources: Option<&Dictionary>,
        mut scale: Scale,
        depth: usize,
    ) -> Result<()> {
        if depth > 32 {
            return Err("слишком много вложенных форм".into());
        }
        let mut stack = Vec::new();
        for op in Content::decode(bytes)?.operations {
            let args = op.operands.as_slice();
            match (op.operator.as_str(), args) {
                ("q", _) => stack.push(scale),
                ("Q", _) => scale = stack.pop().ok_or("лишний оператор Q")?,
                ("cm", _) => scale = scale.concat(args)?,
                ("Tj" | "TJ" | "'" | "\"", _) => self.live_text |= args.iter().any(has_text),
                ("BI", [Object::Stream(image)]) => self.image(doc, &image.dict, scale)?,
                ("Do", [Object::Name(name)]) => {
                    let stream = resources
                        .ok_or("нет ресурсов")?
                        .get_deref(b"XObject", doc)?
                        .as_dict()?
                        .get_deref(name, doc)?
                        .as_stream()?;
                    let dict = &stream.dict;
                    match dict.get_deref(b"Subtype", doc)?.as_name()? {
                        b"Image" => self.image(doc, dict, scale)?,
                        b"Form" => {
                            let mut inner = scale;
                            if dict.has(b"Matrix") {
                                inner =
                                    scale.concat(dict.get_deref(b"Matrix", doc)?.as_array()?)?;
                            }
                            let local =
                                dict.get_deref(b"Resources", doc).and_then(Object::as_dict).ok();
                            self.visit(
                                doc,
                                &stream.get_plain_content_with_limit(64 << 20)?,
                                local.or(resources),
                                inner,
                                depth + 1,
                            )?;
                        }
                        _ => return Err("неизвестный тип XObject".into()),
                    }
                }
                ("BI" | "Do", _) => return Err("не удалось прочитать объект".into()),
                _ => {}
            }
        }
        Ok(())
    }

    fn image(&mut self, doc: &Document, dict: &Dictionary, Scale(a, b, c, d): Scale) -> Result<()> {
        let pixels = |key: &[u8], short: &[u8]| {
            dict.get_deref(key, doc).or_else(|_| dict.get_deref(short, doc))?.as_float_f64()
        };
        for (px, pt) in
            [(pixels(b"Width", b"W")?, a.hypot(b)), (pixels(b"Height", b"H")?, c.hypot(d))]
        {
            let ppi = 72. * px / pt;
            if !ppi.is_finite() || ppi <= 0. {
                return Err("некорректный масштаб растра".into());
            }
            let (min, max) = self.ppi.get_or_insert((ppi, ppi));
            *min = min.min(ppi);
            *max = max.max(ppi);
        }
        Ok(())
    }
}
