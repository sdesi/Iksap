use crate::{Artwork, Result, preflight::Graphics};
use lopdf::{Dictionary, Document, Object, ObjectId, content::Content};

// Only the two basis vectors affect resolution. Translation is irrelevant.
#[derive(Clone, Copy)]
struct Scale(f64, f64, f64, f64);

impl Scale {
    // Верхняя оценка толщины при любом направлении штриха.
    fn max_scale(self) -> f64 {
        let Self(a, b, c, d) = self;
        ((a + d).hypot(b - c) + (a - d).hypot(b + c)) * 0.5
    }

    fn concat(self, matrix: &[Object]) -> Result<Self> {
        let [a, b, c, d, _, _] = matrix else {
            return Err("Invalid matrix".into());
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
    art.visit(doc, &data, resources, Scale(unit, 0., 0., unit), Graphics::default(), 0)?;
    art.checks.icc_cache.clear();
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
        mut graphics: Graphics,
        depth: usize,
    ) -> Result<()> {
        if depth > 32 {
            return Err("Too many nested forms".into());
        }
        let mut stack = Vec::new();
        let mut path = false;
        for op in Content::decode(bytes)?.operations {
            let args = op.operands.as_slice();
            match (op.operator.as_str(), args) {
                ("q", _) if stack.len() >= 512 => {
                    return Err("Graphics stack limit exceeded".into());
                }
                ("q", _) => stack.push((scale, graphics.clone())),
                ("Q", _) => (scale, graphics) = stack.pop().ok_or("Unmatched Q operator")?,
                ("cm", _) => scale = scale.concat(args)?,
                ("Tj" | "TJ" | "'" | "\"", _) if args.iter().any(has_text) => {
                    self.live_text = true;
                    graphics.text(&mut self.checks);
                }
                ("l" | "c" | "v" | "y" | "re", _) => path = true,
                ("n", _) => path = false,
                (kind @ ("S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*"), _) => {
                    if path {
                        graphics.path(
                            &mut self.checks,
                            !matches!(kind, "S" | "s"),
                            !matches!(kind, "f" | "F" | "f*"),
                            scale.max_scale(),
                        );
                        path = false;
                    }
                }
                ("BI", [Object::Stream(image)]) => {
                    graphics.external(doc, resources, Some(&image.dict), &mut self.checks);
                    self.image(doc, &image.dict, scale)?;
                }
                ("Do", [Object::Name(name)]) => {
                    let stream = resources
                        .ok_or("Missing resources")?
                        .get_deref(b"XObject", doc)?
                        .as_dict()?
                        .get_deref(name, doc)?
                        .as_stream()?;
                    let dict = &stream.dict;
                    match dict.get_deref(b"Subtype", doc)?.as_name()? {
                        b"Image" => {
                            graphics.external(doc, resources, Some(dict), &mut self.checks);
                            self.image(doc, dict, scale)?;
                        }
                        b"Form" => {
                            self.checks.transparency |= dict
                                .get_deref(b"Group", doc)
                                .and_then(Object::as_dict)
                                .and_then(|d| d.get_deref(b"S", doc))
                                .and_then(Object::as_name)
                                .is_ok_and(|s| s == b"Transparency");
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
                                graphics.clone(),
                                depth + 1,
                            )?;
                        }
                        _ => return Err("Unknown XObject type".into()),
                    }
                }
                ("BI" | "Do", _) => return Err("Could not read object".into()),
                (kind, _) => graphics.operator(doc, resources, kind, args, &mut self.checks),
            }
        }
        Ok(())
    }

    fn image(&mut self, doc: &Document, dict: &Dictionary, Scale(a, b, c, d): Scale) -> Result<()> {
        self.images += 1;
        let pixels = |key: &[u8], short: &[u8]| {
            dict.get_deref(key, doc).or_else(|_| dict.get_deref(short, doc))?.as_float_f64()
        };
        for (px, pt) in
            [(pixels(b"Width", b"W")?, a.hypot(b)), (pixels(b"Height", b"H")?, c.hypot(d))]
        {
            let ppi = 72. * px / pt;
            if !ppi.is_finite() || ppi <= 0. {
                return Err("Invalid image scale".into());
            }
            let (min, max) = self.ppi.get_or_insert((ppi, ppi));
            *min = min.min(ppi);
            *max = max.max(ppi);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{Stream, dictionary};

    fn analyze(content: &[u8], resources: Dictionary) -> Artwork {
        let mut doc = Document::new();
        let data = doc.add_object(Stream::new(dictionary! {}, content.to_vec()));
        let page = doc.add_object(dictionary! {"Type" => "Page", "Contents" => data});
        scan(&doc, page, Some(&resources), 1.).unwrap()
    }

    #[test]
    fn only_painted_objects_and_used_fonts_count() {
        let res = dictionary! {
            "Font" => dictionary! {"F" => dictionary!{"Subtype" => "Type1", "BaseFont" => "Example"}}
        };
        let empty = analyze(b"1 0 0 rg 0 0 10 10 re W n BT /F 10 Tf () Tj ET", res.clone());
        assert!(!empty.live_text && !empty.checks.painted);
        assert!(empty.checks.missing_fonts.is_empty() && empty.checks.colors.is_empty());
        let a = analyze(b"BT /F 10 Tf 0.8 0.8 0.8 1 k (txt) Tj ET", res);
        assert!(a.checks.rich_black_text && a.checks.missing_fonts.contains("Example"));
        assert!((a.checks.max_cmyk.unwrap() - 340.).abs() < 0.001);
        let black = analyze(b"BT /Missing 10 Tf 0 0 0 1 k (K) Tj ET", dictionary! {});
        assert!(black.checks.unknown_font && !black.checks.rich_black_text);
    }

    #[test]
    fn stroke_fill_and_saved_graphics_are_independent() {
        let res = dictionary! {
            "ExtGState" => dictionary! {"OP" => dictionary!{"OP" => true, "op" => false, "ca" => 0.5}}
        };
        let fill = analyze(b"/OP gs 0 0 0 0 k 0 0 1 1 re f", res.clone()).checks;
        assert!(fill.transparency && !fill.white_overprint && !fill.overprint);
        let stroke = analyze(b"/OP gs 0 0 0 0 K 0 0 1 1 re S", res.clone()).checks;
        assert!(!stroke.transparency && stroke.white_overprint && stroke.overprint);
        let restored = analyze(b"q /OP gs 1 0 0 rg Q 0 0 1 1 re B", res).checks;
        assert!(!restored.overprint && !restored.transparency);
        assert_eq!(restored.colors.into_iter().collect::<Vec<_>>(), ["Gray"]);
    }

    #[test]
    fn three_channel_profiles_are_not_always_rgb() {
        for (signature, name) in [(b"RGB ", "RGB"), (b"Lab ", "Lab")] {
            let mut profile = vec![0; 128];
            profile[16..20].copy_from_slice(signature);
            profile[36..40].copy_from_slice(b"acsp");
            let icc = Stream::new(dictionary! {"N" => 3}, profile);
            let cs = Object::Array(vec!["ICCBased".into(), Object::Stream(icc)]);
            let res = dictionary! {"ColorSpace" => dictionary! {"CS1" => cs}};
            let c = analyze(b"/CS1 cs 0 0 0 sc 0 0 1 1 re f", res).checks;
            assert!(c.colors.contains(name) && !c.incomplete);
        }
    }

    #[test]
    fn named_colors_and_scaled_lines() {
        let res = dictionary! {
            "ColorSpace" => dictionary! {
                "Ink" => Object::Array(vec!["Separation".into(), "PANTONE 100".into(), "DeviceCMYK".into(), Object::Null]),
                "Alias" => "DeviceRGB"
            }
        };
        let c =
            analyze(b"/Alias cs 1 0 0 sc /Ink CS 1 SCN 0.25 0 0 0.25 0 0 cm 1 w 0 0 1 1 re B", res)
                .checks;
        assert!(c.colors.contains("RGB") && c.colors.contains("Spot · PANTONE 100"));
        assert!((c.min_line_mm.unwrap() - 25.4 / 288.).abs() < 1e-6);
        assert_eq!(c.max_cmyk, None);
        let unknown = analyze(b"/Missing cs 0 0 1 1 re f", dictionary! {}).checks;
        assert!(unknown.incomplete && unknown.colors.is_empty());
    }
}
