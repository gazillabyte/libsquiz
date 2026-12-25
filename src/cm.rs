// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
// Layout adaptation from LTO-CM-Analyzer, Copyright (c) 2019 Kevin (MIT).
use std::{collections::BTreeSet, fmt};

#[derive(Debug, PartialEq, Eq)]
pub enum CmError {
    IncompleteHeader,
    InvalidChipId,
    UnsupportedTransponder,
    UnknownCapacity,
    UnverifiedGeneration,
    WrongSize { expected: usize, actual: usize },
}

impl fmt::Display for CmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Self::WrongSize { expected, actual } = self {
            return write!(f, "Raw CM size does not match its usable capacity: expected {expected} bytes, got {actual}");
        }
        f.write_str(match self {
            Self::IncompleteHeader => "Raw CM header is incomplete",
            Self::InvalidChipId => "Raw CM serial check byte is invalid",
            Self::UnsupportedTransponder => "Unsupported CM transponder type",
            Self::UnknownCapacity => "Unknown CM size",
            Self::UnverifiedGeneration => "Cannot verify generation for 32 KiB CM, transfer size uncertain",
            Self::WrongSize { .. } => unreachable!(),
        })
    }
}

impl std::error::Error for CmError {}

/// Return the transfer length declared by a raw CM header. For a 32 KiB
/// chip, repeat with the initial 32,640-byte read to verify the generation
/// and determine whether another 96 bytes are needed.
pub fn raw_image_size(image: &[u8]) -> Result<usize, CmError> {
    if image.len() < 32 {
        return Err(CmError::IncompleteHeader);
    }
    if image[..4].iter().fold(0, |sum, value| sum ^ value) != image[4] {
        return Err(CmError::InvalidChipId);
    }
    if !matches!(be16(image, 6), Some(1..=3)) {
        return Err(CmError::UnsupportedTransponder);
    }
    match image[5] {
        4 => Ok(4096),
        8 => Ok(8160),
        16 => Ok(16320),
        32 if image.len() < 32640 => Ok(32640),
        32 => match manufacturer_type(image) {
            Some(0x0100) => Ok(32640),
            Some(0x0200) => Ok(32736),
            _ => Err(CmError::UnverifiedGeneration),
        },
        _ => Err(CmError::UnknownCapacity),
    }
}

pub(crate) fn be16(bytes: &[u8], position: usize) -> Option<u16> {
    let word = bytes.get(position..position + 2)?;
    Some(u16::from_be_bytes([word[0], word[1]]))
}

fn multiply(mut a: u8, mut b: u8) -> u8 {
    let mut result = 0;
    while b != 0 {
        if b & 1 != 0 {
            result ^= a;
        }
        let reduction = if a & 0x80 != 0 { 0x1d } else { 0 };
        a = (a << 1) ^ reduction;
        b >>= 1;
    }
    result
}

fn check_bytes(bytes: &[u8]) -> bool {
    if bytes.len() < 4 {
        return false;
    }
    let (payload, expected) = bytes.split_at(bytes.len() - 4);
    let a201 = (0..201).fold(1, |value, _| multiply(value, 2));
    let a246 = (0..246).fold(1, |value, _| multiply(value, 2));
    let mut check = [0; 4];
    for &byte in payload {
        let feedback = byte ^ check[0];
        let first = multiply(feedback, a201);
        check = [check[1] ^ first, check[2] ^ multiply(feedback, a246), check[3] ^ first, feedback];
    }
    check == expected
}

/// One entry of a checked page table. Its bounds lie inside the image.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Page {
    pub id: u16,
    pub version: u16,
    pub address: usize,
    pub size: usize,
}

impl Page {
    /// The page's bytes, provided that its check bytes are right.
    pub fn checked<'a>(&self, image: &'a [u8]) -> Option<&'a [u8]> {
        let page = image.get(self.address..self.address + self.size)?;
        check_bytes(page).then_some(page)
    }
}

pub(crate) struct Table {
    pub next: usize,
    pub pages: Vec<Page>,
}

/// Read a page table, or return nothing if any of it is inconsistent.
pub(crate) fn read_table(image: &[u8], mut start: usize, allow_padding: bool) -> Option<Table> {
    // Observed unprotected tables have one leading zero-version PAD descriptor.
    // It precedes the checked table, rather than participating in its checksum.
    if allow_padding && image.len().checked_sub(start)? >= 12 && be16(image, start)? == 0x0ffc {
        start += 4;
    }
    if image.len().checked_sub(start)? < 12 {
        return None;
    }
    let first = usize::from(be16(image, start + 2)?);
    if first < start + 12 || first > image.len() {
        return None;
    }
    let mut seen = BTreeSet::new();
    let mut pages = Vec::new();
    let mut previous = first;
    for position in (start..=first - 8).step_by(4) {
        let word = be16(image, position)?;
        let id = word & 0x0fff;
        let address = usize::from(be16(image, position + 2)?);
        if address < previous || address > image.len() {
            return None;
        }
        previous = address;
        if id == 0x0fff {
            return (word == 0x0fff && check_bytes(&image[start..position + 8]))
                .then_some(Table { next: address, pages });
        }
        if id >= 0x0ffc {
            continue;
        }
        let next = usize::from(be16(image, position + 6)?);
        if next > image.len() || next.checked_sub(address)? < 8 || !seen.insert(id) {
            return None;
        }
        let size = usize::from(be16(image, address + 2)?);
        if size < 8 || size > next - address || be16(image, address)? != word {
            return None;
        }
        pages.push(Page { id, version: word >> 12, address, size });
    }
    None
}

/// The page table that starts after the chip header.
pub(crate) fn protected_table(image: &[u8]) -> Option<Table> {
    read_table(image, 36, false)
}

fn manufacturer_type(image: &[u8]) -> Option<u16> {
    let table = protected_table(image)?;
    let page = table.pages.iter().find(|page| page.id == 1 && page.version <= 2 && page.size == 64)?;
    Some(be16(page.checked(image)?, 22)? & 0x3fff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_header_and_refuses_unverified_large_image() {
        let mut image = vec![0; 32];
        image[..8].copy_from_slice(&[1, 2, 3, 4, 4, 4, 0, 1]);
        for (kib, bytes) in [(4, 4096), (8, 8160), (16, 16320), (32, 32640)] {
            image[5] = kib;
            assert_eq!(raw_image_size(&image), Ok(bytes));
        }
        image.resize(32640, 0);
        assert_eq!(raw_image_size(&image), Err(CmError::UnverifiedGeneration));
        image[4] ^= 1;
        assert_eq!(raw_image_size(&image), Err(CmError::InvalidChipId));
    }
}
