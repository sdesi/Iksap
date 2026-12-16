use crate::Result;
use lopdf::{Document, decode_text_string};

pub fn names(doc: &Document) -> Result<Vec<String>> {
    let root = doc.catalog()?;
    if !root.has(b"OutputIntents") {
        return Ok(vec![]);
    }
    let mut names = Vec::new();
    for obj in root.get_deref(b"OutputIntents", doc)?.as_array()? {
        let intent = doc.dereference(obj)?.1.as_dict()?;
        let label = intent
            .get_deref(b"OutputConditionIdentifier", doc)
            .ok()
            .and_then(|o| decode_text_string(o).ok());
        let name = if intent.has(b"DestOutputProfile") {
            let stream = intent.get_deref(b"DestOutputProfile", doc)?.as_stream()?;
            stream
                .get_plain_content_with_limit(16 << 20)
                .ok()
                .and_then(|bytes| description(&bytes))
                .unwrap_or_else(|| "ICC не распознан".into())
        } else {
            "нет встроенного ICC".into()
        };
        names.push(match label {
            Some(id) if id != name && !id.is_empty() => format!("{name} ({id})"),
            _ => name,
        });
    }
    Ok(names)
}

// ICC v2 stores ASCII in desc. ICC v4 uses localized UTF-16BE records.
fn description(data: &[u8]) -> Option<String> {
    fn number(bytes: &[u8], at: usize) -> Option<usize> {
        Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize)
    }
    if data.get(36..40)? != b"acsp" {
        return None;
    }
    let entry = data
        .get(132..)?
        .chunks_exact(12)
        .take(number(data, 128)?)
        .find(|tag| &tag[..4] == b"desc")?;
    let tag = data.get(number(entry, 4)?..)?.get(..number(entry, 8)?)?;
    let s = match tag.get(..4)? {
        b"desc" => std::str::from_utf8(tag.get(12..)?.get(..number(tag, 8)?)?).ok()?.to_owned(),
        b"mluc" if number(tag, 8)? > 0 => {
            let bytes = tag.get(number(tag, 24)?..)?.get(..number(tag, 20)?)?;
            let units = bytes.chunks_exact(2).map(|p| u16::from_be_bytes([p[0], p[1]]));
            String::from_utf16(&units.collect::<Vec<_>>()).ok()?
        }
        _ => return None,
    };
    let s = s.trim_end_matches('\0').trim();
    (!s.is_empty()).then(|| s.to_owned())
}
