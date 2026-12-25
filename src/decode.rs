// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
//! Assemble the report fields that come from cartridge memory.
use crate::cm::{be16, raw_image_size, CmError};
use crate::mam::{application_fields, details, number, padded_ascii, Attributes};
use crate::pages::{decode_pages, mam_attributes};
use crate::{ltfs, squiz};
use serde_json::{json, Map, Value};

/// Convert a complete raw CM image to JSON text, indented and ending with a
/// newline. Identical images give identical text.
pub fn cm_to_json(image: &[u8]) -> Result<String, CmError> {
    decode(image).map(|fields| to_text(&fields))
}

/// Decode a complete raw CM image, in RF memory order, to its JSON fields.
/// Missing and invalid optional values are omitted.
pub fn decode(image: &[u8]) -> Result<Value, CmError> {
    decode_image(image).map(|(fields, _)| fields.into())
}

pub(crate) fn to_text(value: &Value) -> String {
    format!("{value:#}\n")
}

/// Also returns whether an application page was listed but unusable.
pub(crate) fn decode_image(image: &[u8]) -> Result<(Map<String, Value>, bool), CmError> {
    let expected = raw_image_size(image)?;
    if image.len() != expected {
        return Err(CmError::WrongSize { expected, actual: image.len() });
    }
    let (attributes, rejected) = mam_attributes(image);
    let pages = decode_pages(image);

    let mut tape = Map::new();
    let mut put = |key: &str, value: Option<Value>| {
        if let Some(value) = value {
            tape.insert(key.to_owned(), value);
        }
    };
    put("manufacturer", pages.manufacturer.map(Value::from));
    put("serial", pages.serial.map(Value::from));
    put("ltogeneration", pages.generation.map(Value::from));
    put("manufacturedate", pages.manufacture_date.map(Value::from));
    let loads = number(&attributes, 0x0003, 8);
    let usage = match (loads, pages.thread_count) {
        (Some(loads), _) => Some((loads, "MAM 0x0003 load count")),
        (None, Some(threads)) => Some((threads.into(), "CM cartridge-status thread count")),
        (None, None) => None,
    };
    put("usagecount", usage.map(|(count, _)| count.to_string().into()));
    let chip_id: String = image[..4].iter().map(|byte| format!("{byte:02X}")).collect();
    let mut cm = json!({
        "chipid": chip_id,
        "type": be16(image, 6),
        "bytecount": image.len(),
        "nominalcapacitybytes": usize::from(image[5]) * 1024,
    });
    if let Some((_, source)) = usage {
        cm["usagecountsource"] = source.into();
    }
    put("cm", Some(cm));

    let mut document = Map::new();
    document.insert("tape".into(), tape.into());
    if let Some(barcode) = padded_ascii(&attributes, 0x0806, 32) {
        // A blank barcode gives a section with only its source.
        let mut section = Map::new();
        if !barcode.is_empty() {
            section.insert("value".into(), barcode.into());
        }
        section.insert("source".into(), "MAM 0x0806".into());
        document.insert("barcode".into(), section.into());
    }
    document.extend(pages.sections);

    let mut details = details(&attributes);
    if document.contains_key("usage") {
        // The mount pages say more than the MAM drive list.
        details.shift_remove("usage");
    }
    merge(&mut document, details);

    let app = applications(&attributes, pages.generation, document.contains_key("barcode"));
    if !app.is_empty() {
        document["tape"]["app"] = app.into();
    }
    Ok((document, rejected))
}

/// Add fields, merging objects that are already present.
fn merge(target: &mut Map<String, Value>, source: Map<String, Value>) {
    for (key, value) in source {
        match (target.get_mut(&key), value) {
            (Some(Value::Object(target)), Value::Object(source)) => merge(target, source),
            (_, value) => {
                target.insert(key, value);
            }
        }
    }
}

/// Group the recognized application formats, and keep other host attributes
/// losslessly as hexadecimal without claiming a vendor for them.
fn applications(attributes: &Attributes, generation: Option<u32>, has_barcode: bool) -> Map<String, Value> {
    let host = application_fields(attributes);
    let ltfs = ltfs::decode(attributes, generation, &host);
    let squiz = squiz::decode(attributes);
    let (is_ltfs, is_squiz) = (ltfs.is_some(), squiz.is_some());

    let mut unknown = Vec::new();
    for (&id, attribute) in attributes.range(0x0800..) {
        let named = |key: &str| host.contains_key(key);
        // Recognized formats are emitted once as named fields, not repeated raw.
        let known = match id {
            0x0806 if has_barcode => true,
            0x0800..=0x0808 | 0x080b | 0x080c | 0x0820 | 0x0821 | 0x1623 if is_ltfs => true,
            0x0800 => named("applicationvendor"),
            0x0801 => named("applicationname"),
            0x0802 => named("applicationversion"),
            0x0803 | 0x0805 => named("usermediumtextlabel"),
            0x0804 => named("mamwrittendatetime"),
            0x0807 => named("owninghost"),
            0x0808 => named("mediapoolname"),
            0x080b => named("applicationformatversion"),
            0x1700 => is_squiz,
            _ => false,
        };
        if known || attribute.bytes.is_empty() {
            continue;
        }
        let hex: String = attribute.bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        unknown.push(json!({
            "attributeid": format!("0x{id:04x}"),
            "format": attribute.format,
            // CM pages do not record a protection flag.
            "readonly": false,
            "bytecount": attribute.bytes.len(),
            "rawhex": hex,
        }));
    }

    let mut app = Map::new();
    if let Some(ltfs) = ltfs {
        app.insert("ltfs".into(), ltfs.into());
    }
    if let Some(squiz) = squiz {
        app.insert("squiz".into(), squiz.into());
    }
    if !is_ltfs {
        app.extend(host);
    }
    if !unknown.is_empty() {
        app.insert("unknown".into(), unknown.into());
    }
    app
}
