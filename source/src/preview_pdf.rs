//! Читаем общедоступную PDF-часть AI. Состояние слоёв применяется только
//! к копии, возвращаемой в стандартный вывод для окна просмотра.
use lopdf::{Document, Object, ObjectId, decode_text_string, dictionary};
use std::collections::HashSet;
use std::io::{BufWriter, Write};
use std::path::Path;
use iksap::Result;

struct Layer {
    id: ObjectId,
    name: String,
    visible: bool,
}

fn layers(doc: &Document) -> Result<Vec<Layer>> {
    let root = doc.catalog()?;
    if !root.has(b"OCProperties") {
        return Ok(Vec::new());
    }
    let properties = root.get_deref(b"OCProperties", doc)?.as_dict()?;
    let config = properties.get_deref(b"D", doc).and_then(Object::as_dict).ok();
    let setting = |key| config.and_then(|d| d.get_deref(key, doc).ok());
    let base_on = setting(b"BaseState").and_then(|v| v.as_name().ok()) != Some(b"OFF");
    let ids = |key| -> HashSet<ObjectId> {
        setting(key)
            .and_then(|v| v.as_array().ok())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_reference().ok())
            .collect()
    };
    let on = ids(b"ON");
    let off = ids(b"OFF");
    let mut list = Vec::new();
    for item in properties.get_deref(b"OCGs", doc)?.as_array()? {
        let id = item.as_reference()?;
        let group = doc.get_dictionary(id)?;
        let name = group
            .get_deref(b"Name", doc)
            .ok()
            .and_then(|v| decode_text_string(v).ok())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("Layer {}", list.len() + 1));
        list.push(Layer {
            id,
            name: name.replace(['\r', '\n', '\0'], " "),
            visible: !off.contains(&id) && (base_on || on.contains(&id)),
        });
    }
    Ok(list)
}

#[derive(Default)]
pub struct Layers {
    pub names: Vec<String>,
    pub initial: String,
    pub bits: String,
}

impl Layers {
    pub fn from_pdf(doc:&Document) -> Self {
        let list = layers(doc).unwrap_or_default();
        let initial:String = list.iter().map(|l| if l.visible {'1'} else {'0'}).collect();
        Self {names: list.into_iter().map(|l|l.name).collect(),bits:initial.clone(),initial}
    }

    pub fn visibility(&self)->Option<&str> {
        (self.bits != self.initial).then_some(&self.bits)
    }
}

fn change_visibility(doc: &mut Document, groups: &[Layer], bits: &str) -> Result<()> {
    if groups.len() != bits.len() || groups.is_empty() {
        return Err("Layer list changed".into());
    }
    let mut on = Vec::new();
    let mut off = Vec::new();
    for (group, bit) in groups.iter().zip(bits.bytes()) {
        match bit {
            b'1' => on.push(Object::Reference(group.id)),
            b'0' => off.push(Object::Reference(group.id)),
            _ => return Err("Unknown layer mode".into()),
        }
    }
    let all: Vec<_> = groups.iter().map(|g| Object::Reference(g.id)).collect();
    doc.catalog_mut()?.set(
        "OCProperties",
        dictionary! {
            "OCGs" => all.clone(),
            "D" => dictionary! { "BaseState" => "ON", "ON" => on, "OFF" => off, "Order" => all },
        },
    );
    // Приватные данные Illustrator не нужны для растрирования PDF в Windows.
    for id in doc.get_pages().values() {
        doc.get_dictionary_mut(*id)?.remove(b"PieceInfo");
    }
    doc.prune_objects();
    Ok(())
}

fn placeholder(doc: &Document) -> bool {
    let mut pages = doc.page_iter();
    let Some(id) = pages.next() else { return true };
    if pages.next().is_some() {
        return false;
    }
    // Illustrator может сохранить одну страницу с предупреждением вместо макета.
    let Ok(data) = doc.get_page_content_with_limit(id, 1 << 20) else {
        return false;
    };
    if (data.trim_ascii().is_empty() && private_data(doc).is_some()) || warning(&data) {
        return true;
    }
    // В AI предупреждение часто находится внутри формы Fm0, страница только вызывает её.
    doc.objects.values().filter_map(|obj| obj.as_stream().ok()).any(|s| {
        s.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Form")
            && s.content.len() <= (256 << 10)
            && s.content.windows(11).any(|w| w == b"without PDF")
            && warning(&s.content)
    })
}

fn warning(data: &[u8]) -> bool {
    // Слова в предупреждении могут быть разделены кернингом и операторами Tj.
    let mut text = String::new();
    if let Ok(content) = lopdf::content::Content::decode(data) {
        for op in content.operations {
            for arg in op.operands {
                let items = arg.as_array().map(Vec::as_slice).unwrap_or(std::slice::from_ref(&arg));
                for item in items {
                    if let Ok(bytes) = item.as_str() {
                        text.extend(
                            bytes
                                .iter()
                                .filter(|b| b.is_ascii_alphabetic())
                                .map(|b| b.to_ascii_lowercase() as char),
                        );
                    }
                }
            }
        }
    }
    text.contains("savedwithoutpdfcontent") || text.contains("createpdfcompatiblefileoption")
}

fn private_data(doc: &Document) -> Option<&lopdf::Dictionary> {
    let page = doc.get_dictionary(doc.page_iter().next()?).ok()?;
    fn nested<'a>(
        doc: &'a Document,
        d: &'a lopdf::Dictionary,
        key: &[u8],
    ) -> Option<&'a lopdf::Dictionary> {
        d.get_deref(key, doc).ok()?.as_dict().ok()
    }
    let piece = nested(doc, page, b"PieceInfo")?;
    let illustrator = nested(doc, piece, b"Illustrator")?;
    nested(doc, illustrator, b"Private").filter(|d| d.has(b"AIPrivateData1"))
}

// Повторяем импорт маленького одиночного блока AI24 при ошибке Zstandard.
// Уменьшаем заявленное окно только в копии. Проверку самого потока делает декодер.
fn retry_zstd(doc: &mut Document) -> Result<()> {
    let d = private_data(doc).ok_or("Illustrator data missing")?;
    if d.has(b"AIPrivateData2") || d.get(b"CreatorVersion")?.as_i64()? != 24 {
        return Err("Unknown AI format".into());
    }
    let id = d.get(b"AIPrivateData1")?.as_reference()?;
    let stream = doc.get_object_mut(id)?.as_stream_mut()?;
    let prefix = b"%AI24_ZStandard_Data\x28\xb5\x2f\xfd\x00\x88";
    if stream.content.len() > 65536 || !stream.content.starts_with(prefix) {
        return Err("Unexpected compression format".into());
    }
    stream.content[prefix.len() - 1] = 0x58;
    Ok(())
}

pub fn run(path: &Path, mode: &str) -> Result<()> {
    let mut doc = Document::load(path)?;
    if doc.is_encrypted() {
        return Err("Protected PDF".into());
    }
    let mut out = BufWriter::new(std::io::stdout().lock());
    if mode == "ai24" {
        retry_zstd(&mut doc)?;
        doc.save_to(&mut out)?;
    } else if mode == "info" {
        let ai = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ai") || e.eq_ignore_ascii_case("ait"));
        let native = ai && private_data(&doc).is_some();
        if ai && placeholder(&doc) {
            writeln!(out, "{}", if native { "ai-only" } else { "thumbnail" })?;
        } else {
            writeln!(out, "{}", if native { "ai-pdf" } else { "pdf" })?;
            if ai && let Ok(names) = iksap::output_profiles(&doc) {
                for name in names {
                    if !name.starts_with("No embedded") && !name.starts_with("Unrecognized") {
                        writeln!(out, "Profile\t{}", name.replace(['\n','\r','\t'], " "))?;
                        break;
                    }
                }
            }
            for layer in layers(&doc)? {
                writeln!(out, "{}{}", if layer.visible { '1' } else { '0' }, layer.name)?;
            }
        }
    } else {
        let groups = layers(&doc)?;
        change_visibility(&mut doc, &groups, mode)?;
        doc.save_to(&mut out)?;
    }
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_art_and_ai24_retry_limits() {
        let mut doc = Document::new();
        let pages = doc.new_object_id();
        let prefix = b"%AI24_ZStandard_Data\x28\xb5\x2f\xfd\x00\x88";
        let block = doc.add_object(lopdf::Stream::new(dictionary! {}, prefix.to_vec()));
        let data = doc.add_object(dictionary! {"AIPrivateData1"=>block,"CreatorVersion"=>25});
        let piece = dictionary! {"Illustrator"=>dictionary!{"Private"=>data}};
        let page = doc.add_object(dictionary! {"Type"=>"Page","Parent"=>pages,"PieceInfo"=>piece});
        doc.objects.insert(
            pages,
            dictionary! {"Type"=>"Pages","Kids"=>vec![page.into()],"Count"=>1}.into(),
        );
        let root = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
        doc.trailer.set("Root", root);
        assert!(placeholder(&doc));
        assert!(retry_zstd(&mut doc).is_err());
        doc.get_dictionary_mut(data).unwrap().set("CreatorVersion", 24);
        doc.get_dictionary_mut(data).unwrap().set("AIPrivateData2", block);
        assert!(retry_zstd(&mut doc).is_err());
        doc.get_dictionary_mut(data).unwrap().remove(b"AIPrivateData2");
        retry_zstd(&mut doc).unwrap();
        assert_eq!(doc.get_object(block).unwrap().as_stream().unwrap().content.last(), Some(&0x58));
        assert!(retry_zstd(&mut doc).is_err());
    }

    #[test]
    fn ai_warning_in_split_text() {
        let mut doc = Document::new();
        let pages = doc.new_object_id();
        let warning =
            b"BT (This is an Adobe Illustrator file saved) Tj [(without) 30 (PDF Content)] TJ ET";
        let stream = doc.add_object(lopdf::Stream::new(dictionary! {}, warning.to_vec()));
        let page = doc.add_object(dictionary! {"Type"=>"Page","Parent"=>pages,"Contents"=>stream});
        doc.objects.insert(
            pages,
            dictionary! {"Type"=>"Pages","Kids"=>vec![page.into()],"Count"=>1}.into(),
        );
        let root = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
        doc.trailer.set("Root", root);
        assert!(placeholder(&doc));
        assert!(!placeholder(&Document::load("tests/print.pdf").unwrap()));
    }

    #[test]
    fn visibility_round_trip_and_bad_state() {
        let mut doc = Document::load("tests/print.pdf").unwrap();
        let a =
            doc.add_object(dictionary! {"Type"=>"OCG", "Name"=>Object::string_literal("Print")});
        let b = doc.add_object(dictionary! {"Type"=>"OCG", "Name"=>Object::string_literal("Cut")});
        let prefs = doc.add_object(dictionary! {"BaseState"=>"OFF","ON"=>vec![a.into()]});
        doc.catalog_mut().unwrap().set(
            "OCProperties",
            dictionary! {
                "OCGs"=>vec![a.into(),b.into()], "D"=>prefs
            },
        );
        let groups = layers(&doc).unwrap();
        assert_eq!(groups[1].name, "Cut");
        assert!(groups[0].visible && !groups[1].visible);
        assert!(change_visibility(&mut doc, &groups, "0").is_err());
        assert!(change_visibility(&mut doc, &groups, "1a").is_err());
        change_visibility(&mut doc, &groups, "01").unwrap();
        let changed = layers(&doc).unwrap();
        assert!(!changed[0].visible && changed[1].visible);
    }
}
