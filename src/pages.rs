// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
// Layout adaptation from LTO-CM-Analyzer, Copyright (c) 2019 Kevin (MIT),
// and errolt's updated usage layout. See licenses/.
//! The checked cartridge memory pages: identity, mounts, status and MAM.
use crate::cm::{be16, protected_table, read_table, Page};
use crate::mam::{printable, tape_alerts, valid_date, Attribute, Attributes};
use serde_json::{json, Map, Value};

/// What the pages hold. Anything missing, or failing its check, is absent.
#[derive(Default)]
pub(crate) struct Pages {
    pub manufacturer: Option<String>,
    pub serial: Option<String>,
    pub manufacture_date: Option<String>,
    pub generation: Option<u32>,
    pub thread_count: Option<u32>,
    /// Report sections, in the order that the report lists them.
    pub sections: Map<String, Value>,
}

fn number(bytes: &[u8], at: usize, size: usize) -> u64 {
    bytes[at..at + size].iter().fold(0, |value, &byte| value << 8 | u64::from(byte))
}

/// Trimmed printable ASCII, or nothing if empty or not text.
fn text(bytes: &[u8], at: usize, size: usize) -> Option<String> {
    printable(&bytes[at..at + size]).filter(|text| !text.is_empty())
}

fn named(fields: [(&str, Option<String>); 2]) -> Map<String, Value> {
    fields.into_iter().filter_map(|(key, value)| Some((key.to_owned(), value?.into()))).collect()
}

/// One mount: its thread count, for sorting, and its report entry.
fn usage(page: Page, b: &[u8]) -> Option<(u32, Value)> {
    let (shift, id_size, append) = match (page.version, page.size) {
        (0, 64) => (0, 10, 22),
        (1 | 2, 96) => (8, 16, 28),
        _ => return None,
    };
    let drive = named([("manufacturer", text(b, 4, 8)), ("id", text(b, 12, id_size))]);
    let threads = number(b, 24 + shift, 4) as u32;
    if threads == 0 && !drive.contains_key("id") {
        return None; // Unused history slot.
    }
    let mut value = json!({ "pageversion": page.version });
    if !drive.is_empty() {
        value["drive"] = drive.into();
    }
    value["stats"] = json!({
        "suspendedwritesatappend": number(b, append, 2),
        "threadcount": threads,
        // 64-bit counters are text, so that no JSON reader rounds them.
        "datasetswritten": number(b, 28 + shift, 8).to_string(),
        "datasetsread": number(b, 36 + shift, 8).to_string(),
        "writeretries": number(b, 44 + shift, 4),
        "readretries": number(b, 48 + shift, 4),
        "unrecoveredwriteerrors": number(b, 52 + shift, 2),
        "unrecoveredreaderrors": number(b, 54 + shift, 2),
        "suspendedwrites": number(b, 56 + shift, 2),
        "fatalsuspendedwrites": number(b, 58 + shift, 2),
    });
    Some((threads, value))
}

pub(crate) fn decode_pages(image: &[u8]) -> Pages {
    let mut result = Pages::default();
    let Some(protected) = protected_table(image) else { return result };
    for page in &protected.pages {
        let Some(b) = page.checked(image) else { continue };
        match (page.id, page.version, page.size) {
            (1, 0..=2, 64) => {
                result.manufacturer = text(b, 4, 8);
                result.serial = text(b, 12, 10);
                result.manufacture_date = text(b, 24, 8).filter(|date| valid_date(date, 1900));
                let kind = number(b, 22, 2) & 0x3fff;
                if kind.is_power_of_two() && kind.trailing_zeros() < 10 {
                    result.generation = Some(kind.trailing_zeros() + 1);
                }
            }
            (2, 0..=1, 64) => {
                if let Some(name) = text(b, 4, 48) {
                    result.sections.insert("media".into(), json!({ "servowritermanufacturer": name }));
                }
            }
            (0x101, 0, 64) => {
                let drive = named([
                    ("initializingmanufacturer", text(b, 4, 8)),
                    ("initializingid", text(b, 12, 10)),
                ]);
                if !drive.is_empty() {
                    result.sections.insert("drive".into(), drive.into());
                }
            }
            _ => {}
        }
    }

    let Some(unprotected) = read_table(image, protected.next, true) else { return result };
    let mut status = None;
    let mut mounts = Vec::new();
    for page in &unprotected.pages {
        let Some(b) = page.checked(image) else { continue };
        match (page.id, page.version, page.size) {
            (0x108..=0x10b, ..) => mounts.extend(usage(*page, b).map(|mount| (page.id, mount))),
            (0x105, 0 | 2, 32) | (0x105, 3, 64) | (0x105, 4, 96) => status = Some((page.version, b)),
            _ => {}
        }
    }
    // Slots are a ring buffer: physical page order is not chronological.
    mounts.sort_by_key(|(id, (threads, _))| (std::cmp::Reverse(*threads), *id));
    let latest = mounts.first().map(|(_, (threads, _))| *threads);
    if !mounts.is_empty() {
        let mounts: Vec<_> = mounts.into_iter().map(|(_, (_, value))| value).collect();
        result.sections.insert("usage".into(), mounts.into());
    }
    if let Some((version, b)) = status {
        let threads = number(b, 12, 4) as u32;
        // Trust a newer status layout only if the latest mount agrees with it.
        if version == 0 || latest == Some(threads) {
            result.thread_count = Some(threads);
            // Only the thread count of versions 3 and 4 is corroborated. Their
            // other status fields need a separately verified layout.
            if version < 3 {
                result.sections.insert("health".into(), health(b));
            }
        }
    }
    result
}

fn health(b: &[u8]) -> Value {
    let flags = tape_alerts(&b[4..12]);
    let mut health = json!({
        "tapealertclear": flags.is_empty(),
        "tapealertsource": "CM cartridge-status flags",
    });
    if !flags.is_empty() {
        health["tapealertflags"] = flags.into();
    }
    let code = number(b, 16, 2);
    health["unloadstatuscode"] = code.into();
    if let Some(status) = ["normal", "abnormal"].get(code as usize) {
        health["unloadstatus"] = (*status).into();
    }
    health
}

/// The MAM attributes stored on the application page, and whether such a page
/// is listed but could not be used.
pub(crate) fn mam_attributes(image: &[u8]) -> (Attributes, bool) {
    let page = protected_table(image)
        .and_then(|table| read_table(image, table.next, true))
        .and_then(|table| table.pages.into_iter().find(|page| page.id == 0x200));
    match page {
        None => (Attributes::new(), false),
        Some(page) => match page.checked(image).and_then(|b| application_page(page.version, b)) {
            Some(attributes) => (attributes, false),
            None => (Attributes::new(), true),
        },
    }
}

/// A six-byte signature, big-endian ID/length descriptors, and a 0x0FFF/0 end
/// marker. Without the end marker, the complete set is rejected.
fn application_page(version: u16, b: &[u8]) -> Option<Attributes> {
    if b.len() < 18 {
        return None;
    }
    // The page version and the MAM signature are independent. IBM HH5 also
    // stores partitioned MAM002 records in the 1056-byte v0 LTO-5 page.
    let compact = version == 0 && b.len() == 1056;
    match &b[4..10] {
        b"MAM001" if compact => {}
        b"MAM002" if compact || version == 1 => {}
        _ => return None,
    }
    let b = &b[..b.len() - 4];
    let mut result = Attributes::new();
    let mut at = 10;
    while at + 4 <= b.len() {
        let id = be16(b, at)?;
        let word = be16(b, at + 2)?;
        at += 4;
        if id == 0x0fff {
            return (word == 0).then_some(result);
        }
        let bytes = b.get(at..at + usize::from(word & 0x0fff))?;
        at += bytes.len();
        // Nonzero high flags include additional partition-specific records.
        // Do not conflate them with the common values.
        if word & 0xf000 == 0 {
            if let Some(format) = attribute_format(id) {
                if result.insert(id, Attribute { format, bytes: bytes.to_vec() }).is_some() {
                    return None;
                }
            }
        }
    }
    None
}

/// The SCSI format of each supported attribute: 0 binary, 1 ASCII, 2 text.
fn attribute_format(id: u16) -> Option<u8> {
    Some(match id {
        0x0005 | 0x020a..=0x020d | 0x0800..=0x0802 | 0x0804 | 0x0806 | 0x080b => 1,
        0x0803 | 0x0807 | 0x0808 => 2,
        0x0000..=0x0004 | 0x0007 | 0x0009 | 0x0220..=0x0223 | 0x0402 | 0x0403 | 0x0407..=0x0409
        | 0x0805 | 0x080c | 0x0820 | 0x0821 | 0x1623 | 0x1700 => 0,
        _ => return None,
    })
}
