// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
//! Create and validate complete `.squiz` reports.
use crate::cm::CmError;
use crate::decode::{decode_image, to_text};
use serde_json::{Map, Value};
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// The file extension of a saved report. Its contents are UTF-8 JSON.
pub const REPORT_FILE_EXTENSION: &str = ".squiz";

/// Why a report could not be created or accepted.
#[derive(Debug)]
pub enum ReportError {
    Cm(CmError),
    Json(serde_json::Error),
    Contract(&'static str),
}

impl fmt::Display for ReportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cm(error) => write!(f, "{error}"),
            Self::Json(error) => write!(f, "{error}"),
            Self::Contract(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ReportError {}

impl From<CmError> for ReportError {
    fn from(error: CmError) -> Self {
        Self::Cm(error)
    }
}

/// How the cartridge memory was read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Transport {
    #[default]
    Unknown,
    Rfid,
    Scsi,
}

/// The result of the read, regardless of any later update of the chip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReadStatus {
    #[default]
    Unknown,
    Complete,
    Partial,
    Failed,
}

/// What the scanner saw happen. `True` needs a confirmed observation, so an
/// uncertain write is `Unknown`, not `False`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Observation {
    False,
    True,
    #[default]
    Unknown,
    Inapplicable,
}

impl From<Observation> for Value {
    fn from(observation: Observation) -> Self {
        match observation {
            Observation::False => false.into(),
            Observation::True => true.into(),
            Observation::Unknown => "unknown".into(),
            Observation::Inapplicable => "inapplicable".into(),
        }
    }
}

/// What the calling program knows about the scan. Start from
/// [`ReportMetadata::new`] and change what applies.
#[derive(Clone, Debug)]
pub struct ReportMetadata {
    pub scanner: String,
    pub schema_version: String,
    pub creator: String,
    /// Left out of the report if empty.
    pub software_version: String,
    pub transport: Transport,
    pub read_status: ReadStatus,
    pub cm_updated: Observation,
    pub leader_loaded: Observation,
}

impl ReportMetadata {
    /// Metadata with every observation unknown.
    pub fn new(scanner: impl Into<String>, schema_version: impl Into<String>) -> Self {
        Self {
            scanner: scanner.into(),
            schema_version: schema_version.into(),
            creator: "LTO Squiz".into(),
            software_version: String::new(),
            transport: Transport::default(),
            read_status: ReadStatus::default(),
            cm_updated: Observation::default(),
            leader_loaded: Observation::default(),
        }
    }
}

/// Create the JSON text of a complete report from a raw CM image.
///
/// Each report gets a new event UUID and the current time. After a verified
/// update of the same chip, pass the earlier report as `previous` to keep that
/// scan's UUID and time. A `Complete` read is reported as `Partial` if the
/// chip lists an application page that cannot be used.
pub fn create_report(image: &[u8], metadata: &ReportMetadata, previous: Option<&[u8]>) -> Result<String, ReportError> {
    let (fields, rejected) = decode_image(image)?;
    let read_status = match metadata.read_status {
        ReadStatus::Complete if rejected => ReadStatus::Partial,
        status => status,
    };
    let mut time = Value::from(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs()));
    let mut event = Value::from(Uuid::new_v4().to_string());
    if let Some(previous) = previous {
        let mut previous = parse_report(previous)?;
        let same = previous["tape"]["cm"]["chipid"] == fields["tape"]["cm"]["chipid"]
            && previous["tape"].get("serial") == fields["tape"].get("serial")
            && previous["metadata"]["scanner"] == metadata.scanner;
        if !same {
            return Err(ReportError::Contract("Updated CM does not match the original scan"));
        }
        time = previous["metadata"]["scantimestamp"].take();
        event = previous["metadata"]["eventid"].take();
    }

    let mut info = Map::new();
    let mut put = |key: &str, value: Value| info.insert(key.to_owned(), value);
    put("scanner", metadata.scanner.as_str().into());
    put("schemaversion", metadata.schema_version.as_str().into());
    put("creator", metadata.creator.as_str().into());
    if !metadata.software_version.is_empty() {
        put("softwareversion", metadata.software_version.as_str().into());
    }
    put("scantimestamp", time);
    put("eventid", event);
    put("transport", match metadata.transport {
        Transport::Unknown => "unknown",
        Transport::Rfid => "rfid",
        Transport::Scsi => "scsi",
    }.into());
    put("readstatus", match read_status {
        ReadStatus::Unknown => "unknown",
        ReadStatus::Complete => "complete",
        ReadStatus::Partial => "partial",
        ReadStatus::Failed => "failed",
    }.into());
    put("cmupdated", metadata.cm_updated.into());
    put("leaderloaded", metadata.leader_loaded.into());

    let mut report = Map::new();
    report.insert("metadata".into(), info.into());
    report.extend(fields);
    let report = Value::from(report);
    validate(&report)?;
    Ok(to_text(&report))
}

/// Parse a UTF-8 JSON report and validate the same structural landmarks as
/// the desktop validator. Additional application fields are preserved.
pub fn parse_report(bytes: &[u8]) -> Result<Value, ReportError> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let report: Value = serde_json::from_slice(bytes).map_err(ReportError::Json)?;
    validate(&report)?;
    Ok(report)
}

fn validate(report: &Value) -> Result<(), ReportError> {
    use ReportError::Contract;

    let document = report.as_object().ok_or(Contract("Squiz report must be an object"))?;
    let metadata = document.get("metadata").and_then(Value::as_object)
        .ok_or(Contract("Squiz metadata object is missing"))?;
    let tape = document.get("tape").and_then(Value::as_object).filter(|value| !value.is_empty())
        .ok_or(Contract("Squiz tape object is missing or empty"))?;

    for key in ["creator", "scanner", "schemaversion", "eventid"] {
        let value = metadata.get(key).and_then(Value::as_str);
        if !value.is_some_and(|value| value.bytes().any(|c| !matches!(c, b' ' | b'\t' | b'\r' | b'\n'))) {
            return Err(Contract("Squiz metadata identity is incomplete"));
        }
    }
    if metadata.get("scantimestamp").and_then(Value::as_u64).is_none() {
        return Err(Contract("Squiz creation time must be nonnegative epoch seconds"));
    }
    if document.contains_key("source") || document.contains_key("vendor") {
        return Err(Contract("External enrichment sections are not supported"));
    }
    let chip_id = tape.get("cm").and_then(|cm| cm.get("chipid")).and_then(Value::as_str);
    if !chip_id.is_some_and(|id| id.len() == 8 && id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'A'..=b'F'))) {
        return Err(Contract("Missing or invalid tape.cm.chipid: expected eight uppercase hexadecimal characters"));
    }
    if let Some(app) = tape.get("app") {
        let app = app.as_object().ok_or(Contract("Squiz applications must be an object"))?;
        for key in ["ltfs", "squiz"] {
            if app.get(key).is_some_and(|value| !value.is_object()) {
                return Err(Contract("Known application section must be an object"));
            }
        }
        if app.get("unknown").is_some_and(|value| !value.is_array()) {
            return Err(Contract("Unknown applications must be an array"));
        }
    }
    if let Some(usage) = document.get("usage") {
        let usage = usage.as_array().ok_or(Contract("Squiz usage must be an array"))?;
        if usage.iter().any(|mount| !mount.is_object()) {
            return Err(Contract("Squiz usage entries must be objects"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_report_contract() {
        let report = json!({
            "metadata":{"creator":"LTO Squiz","scanner":"Synthetic","schemaversion":"1.0",
                        "eventid":"fixture","scantimestamp":0},
            "tape":{"cm":{"chipid":"010203AB"},"app":{"ltfs":{},"squiz":{},"unknown":[]}},
            "usage":[{}],
        });
        assert_eq!(parse_report(&serde_json::to_vec(&report).unwrap()).unwrap(), report);
        for (path, bad) in [
            ("/tape/cm/chipid", json!("010203ab")),
            ("/metadata/scantimestamp", json!(-1)),
            ("/metadata/scantimestamp", json!(1.0)),
            ("/metadata/scanner", json!(" \t")),
            ("/tape/app/ltfs", json!(false)),
            ("/tape/app/unknown", json!({})),
            ("/usage/0", json!(null)),
        ] {
            let mut invalid = report.clone();
            *invalid.pointer_mut(path).unwrap() = bad;
            assert!(parse_report(&serde_json::to_vec(&invalid).unwrap()).is_err(), "{path}");
        }
        assert!(parse_report(b"{").is_err());
    }
}
