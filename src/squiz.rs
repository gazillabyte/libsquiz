// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
//! The version 1 Squiz record in private attribute 0x1700: 128 bytes, with
//! big-endian numbers, network-order UUIDs and a final CRC-32/ISO-HDLC.
use crate::mam::{printable, Attributes};
use serde_json::{json, Map, Value};
use uuid::Uuid;

/// The record's fields, or nothing if it is absent, foreign or damaged.
pub(crate) fn decode(attributes: &Attributes) -> Option<Map<String, Value>> {
    let attribute = attributes.get(&0x1700).filter(|attribute| attribute.format <= 1)?;
    let b: &[u8; 128] = attribute.bytes.as_slice().try_into().ok()?;
    let number = |at: usize, size: usize| b[at..at + size].iter().fold(0, |value, &byte| value << 8 | u64::from(byte));
    let id = |at: usize| Uuid::from_slice(&b[at..at + 16]).ok().filter(|id| !id.is_nil()).map(|id| Value::from(id.to_string()));
    let time = |at: usize| Some(number(at, 8)).filter(|&time| time != 0).map(Value::from);

    if !b.starts_with(b"SQIZ") || number(4, 2) != 1 || number(124, 4) != u64::from(crc32(&b[..124])) || b[102..124] != [0; 22] {
        return None;
    }
    let barcode = &b[64..74];
    let end = barcode.iter().position(|&byte| byte == 0).unwrap_or(barcode.len());
    if barcode[end..].iter().any(|&byte| byte != 0) || printable(&barcode[..end]).is_none() {
        return None;
    }
    let barcode: String = barcode[..end].iter().map(|&byte| byte as char).collect();

    // Bit n of the presence flags belongs to field n, in the layout's order.
    let fields = [
        ("owneruuid", id(8)),
        ("reselleruuid", id(24)),
        ("orderuuid", id(40)),
        ("dispatchtimestamp", time(56)),
        ("barcode", (!barcode.is_empty()).then(|| barcode.into())),
        ("lastscanuuid", id(74)),
        ("lastscantimestamp", time(90)),
    ];
    let flags = fields.iter().enumerate().fold(0, |flags, (bit, (_, value))| flags | u64::from(value.is_some()) << bit);
    if flags != number(6, 2) {
        return None;
    }
    let mut result = Map::new();
    result.insert("version".into(), json!(1));
    result.insert("updatecounter".into(), number(98, 4).into());
    result.extend(fields.into_iter().filter_map(|(key, value)| Some((key.to_owned(), value?))));
    Some(result)
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| (crc >> 1) ^ (0xedb8_8320 * (crc & 1)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_standard_crc() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }
}
