// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
//! Named capacity, activity, host and media properties from MAM attributes.
//! Dates without a recorded timezone are never marked UTC. Unknown encodings
//! and invalid optional values are omitted, never guessed.
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub(crate) struct Attribute {
    /// The SCSI format code: 0 binary, 1 ASCII, 2 text.
    pub format: u8,
    pub bytes: Vec<u8>,
}

pub(crate) type Attributes = BTreeMap<u16, Attribute>;

/// Remove trailing blanks and NULs. Nothing if the rest is not printable ASCII.
pub(crate) fn printable(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().rposition(|&byte| byte != b' ' && byte != 0).map_or(0, |last| last + 1);
    let text = &bytes[..end];
    text.iter().all(|byte| (32..=126).contains(byte)).then(|| text.iter().map(|&byte| byte as char).collect())
}

pub(crate) fn valid_date(date: &str, first_year: u32) -> bool {
    if date.len() != 8 || !date.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    let part = |range: std::ops::Range<usize>| date[range].parse::<u32>().unwrap_or(0);
    let (year, month, day) = (part(0..4), part(4..6), part(6..8));
    let days = match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    year >= first_year && (1..=days).contains(&day)
}

/// Raw bytes of a binary attribute.
pub(crate) fn binary(attributes: &Attributes, id: u16) -> Option<&[u8]> {
    attributes.get(&id).filter(|attribute| attribute.format == 0).map(|attribute| attribute.bytes.as_slice())
}

/// A binary number of exactly this width.
pub(crate) fn number(attributes: &Attributes, id: u16, width: usize) -> Option<u64> {
    let bytes = binary(attributes, id).filter(|bytes| bytes.len() == width)?;
    Some(bytes.iter().fold(0, |value, &byte| value << 8 | u64::from(byte)))
}

/// A nonempty ASCII attribute of exactly this width.
pub(crate) fn ascii(attributes: &Attributes, id: u16, width: usize) -> Option<String> {
    padded_ascii(attributes, id, width).filter(|text| !text.is_empty())
}

/// An ASCII attribute of exactly this width, which may be blank.
pub(crate) fn padded_ascii(attributes: &Attributes, id: u16, width: usize) -> Option<String> {
    let attribute = attributes.get(&id)?;
    if attribute.format != 1 || attribute.bytes.len() != width {
        return None;
    }
    printable(&attribute.bytes)
}

/// A text attribute, using the encoding in the localization attribute.
fn text(attributes: &Attributes, id: u16, width: usize) -> Option<String> {
    let attribute = attributes.get(&id).filter(|attribute| attribute.bytes.len() == width)?;
    if attribute.format != 2 {
        return ascii(attributes, id, width);
    }
    let encoding = match attributes.get(&0x0805) {
        None => 0,
        Some(_) => number(attributes, 0x0805, 1)?,
    };
    let bytes = &attribute.bytes;
    let text = match encoding {
        0 | 0x81 => {
            let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len());
            let text = std::str::from_utf8(&bytes[..end]).ok()?;
            if encoding == 0 && !text.is_ascii() {
                return None;
            }
            text.to_owned()
        }
        // UCS-2 has no surrogate pairs, so char::from_u32 rejects both halves.
        0x80 if bytes.len() % 2 == 0 => (0..bytes.len())
            .step_by(2)
            .map(|at| u32::from(bytes[at]) << 8 | u32::from(bytes[at + 1]))
            .take_while(|&code| code != 0)
            .map(char::from_u32)
            .collect::<Option<String>>()?,
        _ => return None,
    };
    let text = text.trim_end_matches(' ');
    (!text.is_empty() && !text.bytes().any(|byte| byte < 32 || byte == 127)).then(|| text.to_owned())
}

/// Application identity, localized labels and media pool.
pub(crate) fn application_fields(attributes: &Attributes) -> Map<String, Value> {
    let mut fields = Map::new();
    let mut put = |key: &str, value: Option<String>| {
        if let Some(value) = value {
            fields.insert(key.to_owned(), value.into());
        }
    };
    put("applicationvendor", ascii(attributes, 0x0800, 8));
    put("applicationname", ascii(attributes, 0x0801, 32));
    put("applicationversion", ascii(attributes, 0x0802, 8));
    put("applicationformatversion", ascii(attributes, 0x080b, 16));
    put("usermediumtextlabel", text(attributes, 0x0803, 160));
    put("owninghost", text(attributes, 0x0807, 80));
    put("mamwrittendatetime", ascii(attributes, 0x0804, 12).and_then(|date| written_time(&date)));
    if let Some(pool) = text(attributes, 0x0808, 160) {
        // "name[additional information]", where either part may be missing.
        match pool.split_once('[') {
            None if !pool.contains(']') => put("mediapoolname", Some(pool)),
            Some((name, rest)) if !name.contains(']') => {
                if let Some(extra) = rest.strip_suffix(']').filter(|extra| !extra.contains(['[', ']'])) {
                    put("mediapoolname", Some(name.to_owned()).filter(|name| !name.is_empty()));
                    put("mediapooladditionalinfo", Some(extra.to_owned()).filter(|extra| !extra.is_empty()));
                }
            }
            _ => {}
        }
    }
    fields
}

fn written_time(date: &str) -> Option<String> {
    if date.len() != 12 || !date.bytes().all(|byte| byte.is_ascii_digit()) || !valid_date(&date[..8], 1) {
        return None;
    }
    let (hour, minute) = (&date[8..10], &date[10..]);
    // The standard allows 24:00 for the end of a day.
    ((hour < "24" && minute < "60") || (hour == "24" && minute == "00"))
        .then(|| format!("{}-{}-{}T{hour}:{minute}", &date[..4], &date[4..6], &date[6..8]))
}

/// The part of the report that comes from standard MAM attributes.
pub(crate) fn details(attributes: &Attributes) -> Map<String, Value> {
    let mut capacity = Map::new();
    // These count mebibytes. A value that cannot be one is "not available".
    let bytes = |id| number(attributes, id, 8)?.checked_mul(1 << 20);
    let (maximum, remaining) = (bytes(0x0001), bytes(0x0000));
    if let Some(maximum) = maximum {
        capacity.insert("maximumbytes".into(), maximum.to_string().into());
    }
    if let Some(remaining) = remaining {
        capacity.insert("remainingbytes".into(), remaining.to_string().into());
    }
    if let (Some(maximum), Some(remaining)) = (maximum, remaining) {
        match maximum.checked_sub(remaining) {
            Some(used) => capacity.insert("usedbytes".into(), used.to_string().into()),
            None => capacity.insert("measurementsconsistent".into(), false.into()),
        };
    }
    if !capacity.is_empty() {
        capacity.insert("partition".into(), 0.into());
    }

    let mut activity = Map::new();
    for (key, id) in [
        ("lifetimewrittenbytes", 0x0220),
        ("lifetimereadbytes", 0x0221),
        ("lastmountwrittenbytes", 0x0222),
        ("lastmountreadbytes", 0x0223),
    ] {
        if let Some(bytes) = bytes(id) {
            activity.insert(key.into(), bytes.to_string().into());
        }
    }

    let mut tape = Map::new();
    for (key, section) in [("capacity", capacity), ("activity", activity)] {
        if !section.is_empty() {
            tape.insert(key.into(), section.into());
        }
    }
    if let Some(available) = number(attributes, 0x0004, 8).filter(|&bytes| bytes != u64::MAX) {
        tape.insert("cm".into(), json!({ "availablebytes": available.to_string() }));
    }
    for (key, id, width) in
        [("initializationcount", 0x0007, 2), ("lengthmetres", 0x0402, 4), ("widthtenthmillimetres", 0x0403, 4)]
    {
        if let Some(value) = number(attributes, id, width) {
            tape.insert(key.into(), value.into());
        }
    }
    if let Some(code) = number(attributes, 0x0408, 1) {
        match code {
            0 => tape.insert("mediumtype".into(), "data".into()),
            1 => tape.insert("mediumtype".into(), "cleaning".into()),
            0x80 => tape.insert("mediumtype".into(), "worm".into()),
            _ => tape.insert("mediumtypecode".into(), code.into()),
        };
        if let (1, Some(cycles)) = (code, number(attributes, 0x0409, 2)) {
            tape.insert("maximumcleaningcycles".into(), cycles.into());
        }
    }

    let mut result = Map::new();
    if !tape.is_empty() {
        result.insert("tape".into(), tape.into());
    }
    if let Some(alerts) = binary(attributes, 0x0002).filter(|bytes| bytes.len() == 8) {
        let flags = tape_alerts(alerts);
        let mut health = json!({ "tapealertclear": flags.is_empty() });
        if !flags.is_empty() {
            health["tapealertflags"] = flags.into();
        }
        health["tapealertsource"] = "MAM previous-load flags".into();
        result.insert("health".into(), health);
    }
    let usage: Vec<_> = (0..4).filter_map(|mounts| previous_drive(attributes, mounts)).collect();
    if !usage.is_empty() {
        result.insert("usage".into(), usage.into());
    }
    result
}

/// The drive of the last mount (0), or of the mounts before it.
fn previous_drive(attributes: &Attributes, mounts_ago: u16) -> Option<Value> {
    let attribute = attributes.get(&(0x020a + mounts_ago))?;
    if attribute.format != 1 || attribute.bytes.len() != 40 {
        return None;
    }
    let (manufacturer, id) = attribute.bytes.split_at(8);
    let mut drive = Map::new();
    for (key, bytes) in [("manufacturer", manufacturer), ("id", id)] {
        if let Some(value) = printable(bytes).filter(|text| !text.is_empty()) {
            drive.insert(key.into(), value.into());
        }
    }
    (!drive.is_empty()).then(|| json!({ "mountsago": mounts_ago, "drive": drive }))
}

/// The names of the flags that are set, where the first bit is flag 1.
pub(crate) fn tape_alerts(bytes: &[u8]) -> Vec<String> {
    (0..bytes.len() * 8).filter(|bit| bytes[bit / 8] & (0x80 >> (bit % 8)) != 0).map(|bit| tape_alert(bit + 1)).collect()
}

fn tape_alert(flag: usize) -> String {
    match flag {
        1 => "read_warning",
        2 => "write_warning",
        3 => "hard_error",
        4 => "media_error",
        5 => "read_failure",
        6 => "write_failure",
        7 => "media_life",
        8 => "not_data_grade",
        9 => "write_protected",
        10 => "no_removal",
        11 => "cleaning_media",
        12 => "unsupported_format",
        14 => "unrecoverable_mechanical_failure",
        15 => "memory_chip_failure",
        16 => "forced_eject",
        17 => "read_only_format",
        18 => "cartridge_directory_corrupted",
        20 => "clean_now",
        21 => "clean_periodic",
        22 => "expired_cleaning_media",
        23 => "invalid_cleaning_media",
        30 => "hardware_a",
        31 => "hardware_b",
        32 => "interface",
        33 => "eject_media",
        34 => "firmware_download_failed",
        36 => "drive_temperature",
        37 => "drive_voltage",
        38 => "predictive_failure",
        39 => "diagnostics_required",
        50 => "lost_statistics",
        51 => "tape_directory_invalid_at_unload",
        52 => "tape_system_area_write_failure",
        53 => "tape_system_area_read_failure",
        54 => "no_start_of_data",
        55 => "load_failure",
        _ => return format!("unmapped_flag_{flag}"),
    }
    .to_owned()
}
