// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
//! LTFS identification from host attributes. It does not inspect or verify the
//! index on the tape itself.
use crate::cm::be16;
use crate::mam::{ascii, binary, printable, Attributes};
use serde_json::{json, Map, Value};

/// LTFS fields, only if the generation and application name establish LTFS.
/// Missing data is not reported as "not LTFS".
pub(crate) fn decode(attributes: &Attributes, generation: Option<u32>, host: &Map<String, Value>) -> Option<Map<String, Value>> {
    let name = ascii(attributes, 0x0801, 32)?;
    if generation? < 5 || !(name == "LTFS" || name.starts_with("LTFS ")) {
        return None;
    }
    let mut result = Map::new();
    result.insert("eligible".into(), true.into());
    result.insert("isltfs".into(), true.into());
    result.insert("evidence".into(), "MAM application-name marker (not a tape-index verification)".into());
    for key in ["applicationvendor", "applicationname", "applicationversion", "applicationformatversion"] {
        if let Some(value) = host.get(key) {
            result.insert(key.into(), value.clone());
        }
    }

    let change = binary(attributes, 0x0009).filter(|bytes| !bytes.is_empty());
    let change_value = change.map(decimal);
    if let (Some(bytes), Some(value)) = (change, &change_value) {
        let reliable = bytes.iter().any(|&byte| byte != 0) && bytes.iter().any(|&byte| byte != 0xff);
        result.insert("volumechangereference".into(), json!({ "value": value, "reliable": reliable }));
    }
    let mut volume = binary(attributes, 0x0820).and_then(uuid);
    if let Some(coherency) = binary(attributes, 0x080c).and_then(|b| coherency(b, change_value.as_deref(), &mut volume)) {
        result.insert("volumecoherencyinformation".into(), coherency.into());
    }
    if let Some(volume) = volume {
        result.insert("volumeuuid".into(), volume.into());
    }
    if let Some(pool) = binary(attributes, 0x0821).and_then(uuid) {
        result.insert("mediapooluuid".into(), pool.into());
    }
    if let Some(&[code]) = binary(attributes, 0x1623) {
        let meaning = match code {
            0 => "unlocked",
            1 => "locked_by_user",
            2 => "permanent_write_error_unspecified",
            3 => "permanently_locked_by_user",
            4 => "permanent_write_error_data_partition",
            5 => "permanent_write_error_index_partition",
            6 => "permanent_write_error_both_partitions",
            _ => "unknown",
        };
        result.insert("volumelockstate".into(), json!({ "code": code, "meaning": meaning }));
    }
    for (key, value) in host {
        result.insert(key.clone(), value.clone());
    }
    Some(result)
}

/// The volume coherency record: a length-prefixed change reference, the index
/// generation and block, then the application's own data. Its volume UUID is
/// used if the volume has none of its own.
fn coherency(b: &[u8], change: Option<&str>, volume: &mut Option<String>) -> Option<Map<String, Value>> {
    let (&size, rest) = b.split_first()?;
    let recorded = rest.get(..usize::from(size))?;
    let rest = &rest[usize::from(size)..];
    let data = rest.get(18..)?;
    if data.len() != usize::from(be16(rest, 16)?) {
        return None;
    }
    let mut result = Map::new();
    result.insert("indexgeneration".into(), decimal(&rest[..8]).into());
    result.insert("indexblock".into(), decimal(&rest[8..16]).into());
    if !recorded.is_empty() {
        let recorded = decimal(recorded);
        if let Some(change) = change {
            result.insert("changereferencematches".into(), (recorded == change).into());
        }
        if change != Some(recorded.as_str()) {
            result.insert("recordedchangereference".into(), recorded.into());
        }
    }
    if data.len() >= 43 && data.starts_with(b"LTFS\0") && data[41] == 0 {
        if let Some(recorded) = uuid(&data[5..41]) {
            match volume {
                Some(volume) => {
                    let matches = volume.eq_ignore_ascii_case(&recorded);
                    result.insert("volumeuuidmatches".into(), matches.into());
                    if !matches {
                        result.insert("recordedvolumeuuid".into(), recorded.into());
                    }
                }
                None => *volume = Some(recorded),
            }
        }
        result.insert("acsiversion".into(), data[42].into());
    }
    Some(result)
}

/// A UUID stored as 36 characters of text, returned as recorded.
fn uuid(bytes: &[u8]) -> Option<String> {
    let text = printable(bytes)?;
    let valid = bytes.len() == 36 && text.len() == 36 && text.bytes().enumerate().all(|(at, byte)| match at {
        8 | 13 | 18 | 23 => byte == b'-',
        _ => byte.is_ascii_hexdigit(),
    });
    valid.then_some(text)
}

/// An unsigned big-endian number of any length, as decimal digits.
fn decimal(bytes: &[u8]) -> String {
    const LIMB: u64 = 1_000_000_000;
    let mut limbs = vec![0u64]; // Least significant first.
    for &byte in bytes {
        let mut carry = u64::from(byte);
        for limb in &mut limbs {
            carry += *limb << 8;
            *limb = carry % LIMB;
            carry /= LIMB;
        }
        if carry != 0 {
            limbs.push(carry);
        }
    }
    let mut digits = limbs.pop().unwrap_or(0).to_string();
    for limb in limbs.iter().rev() {
        digits += &format!("{limb:09}");
    }
    digits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_long_numbers() {
        assert_eq!(decimal(&[]), "0");
        assert_eq!(decimal(&[0, 0]), "0");
        assert_eq!(decimal(&[0xff; 8]), u64::MAX.to_string());
        assert_eq!(decimal(&[0xff; 16]), u128::MAX.to_string());
        assert_eq!(decimal(&10u128.pow(27).to_be_bytes()), 10u128.pow(27).to_string());
    }
}
