// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
//! Stateless conversion of raw LTO cartridge memory (CM) to Squiz JSON.
//!
//! [`cm_to_json`] gives only the fields recorded on the chip, and is identical
//! for identical bytes. [`create_report`] adds the metadata that a `.squiz`
//! report needs. The library performs no device, file or network access.

mod cm;
mod decode;
mod ffi;
mod ltfs;
mod mam;
mod pages;
mod report;
mod squiz;

pub use cm::{raw_image_size, CmError};
pub use decode::{cm_to_json, decode};
pub use report::{
    create_report, parse_report, Observation, ReadStatus, ReportError, ReportMetadata, Transport,
    REPORT_FILE_EXTENSION,
};
