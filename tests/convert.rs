// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
//! Compare whole conversions with the C++ library's output. `tests/data` holds
//! generated images only, never the memory of a real cartridge.
use serde_json::Value;
use squiz_rust::*;
use std::{fs, path::PathBuf};

fn data() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data")
}

fn image() -> Vec<u8> {
    fs::read(data().join("synthetic-01.cm")).unwrap()
}

#[test]
fn matches_the_cpp_library() {
    let mut count = 0;
    for entry in fs::read_dir(data()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "cm") {
            let expected = fs::read_to_string(path.with_extension("json")).unwrap();
            assert_eq!(cm_to_json(&fs::read(&path).unwrap()).unwrap(), expected, "{}", path.display());
            count += 1;
        }
    }
    assert_eq!(count, 11);
}

#[test]
fn refuses_incomplete_images() {
    let image = image();
    assert_eq!(cm_to_json(&image[..31]), Err(CmError::IncompleteHeader));
    assert_eq!(
        cm_to_json(&image[..image.len() - 1]),
        Err(CmError::WrongSize { expected: image.len(), actual: image.len() - 1 })
    );
}

#[test]
fn damaged_pages_are_omitted() {
    // Damage each byte of the tables and first pages in turn: this must never
    // panic, and the chip's identity must survive.
    let mut sizes = std::collections::BTreeSet::new();
    for entry in fs::read_dir(data()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "cm") {
            continue;
        }
        let image = fs::read(path).unwrap();
        let chip = decode(&image).unwrap()["tape"]["cm"]["chipid"].clone();
        sizes.insert(image.len());
        for at in 32..1024 {
            let mut damaged = image.clone();
            damaged[at] ^= 0x55;
            match decode(&damaged) {
                Ok(fields) => assert_eq!(fields["tape"]["cm"]["chipid"], chip),
                // The size of a 32 KiB chip depends on its manufacturer page.
                Err(error) => assert!(error == CmError::UnverifiedGeneration && image[5] == 32, "{error}"),
            }
        }
    }
    assert!(sizes.len() >= 5);
}

#[test]
fn creates_and_refreshes_reports() {
    let image = image();
    let mut metadata = ReportMetadata::new("Kmoon 日本", "1.0");
    metadata.transport = Transport::Rfid;
    metadata.cm_updated = Observation::False;
    metadata.leader_loaded = Observation::Inapplicable;
    let text = create_report(&image, &metadata, None).unwrap();
    let mut report = parse_report(text.as_bytes()).unwrap();
    assert_eq!(report.as_object().unwrap().keys().next().unwrap(), "metadata");
    let info = report.as_object_mut().unwrap().shift_remove("metadata").unwrap();
    assert_eq!(report, decode(&image).unwrap());
    assert_eq!(info["scanner"], "Kmoon 日本");
    assert_eq!(info["transport"], "rfid");
    assert_eq!(info["cmupdated"], false);
    assert_eq!(info["leaderloaded"], "inapplicable");

    let identity = |text: &str| -> (Value, Value) {
        let report = parse_report(text.as_bytes()).unwrap();
        (report["metadata"]["eventid"].clone(), report["metadata"]["scantimestamp"].clone())
    };
    assert_ne!(identity(&create_report(&image, &metadata, None).unwrap()).0, info["eventid"]);
    metadata.cm_updated = Observation::True;
    let refreshed = create_report(&image, &metadata, Some(text.as_bytes())).unwrap();
    assert_eq!(identity(&refreshed), identity(&text));

    metadata.scanner = "Another scanner".into();
    assert!(create_report(&image, &metadata, Some(text.as_bytes())).is_err());
    metadata.scanner = " ".into();
    assert!(create_report(&image, &metadata, None).is_err());
}

#[test]
fn reports_an_unusable_application_page_as_partial() {
    let mut metadata = ReportMetadata::new("Test", "1.0");
    metadata.read_status = ReadStatus::Complete;
    let status = |image: &[u8]| {
        let report = create_report(image, &metadata, None).unwrap();
        parse_report(report.as_bytes()).unwrap()["metadata"]["readstatus"].clone()
    };
    let mut image = image();
    assert_eq!(status(&image), "complete");
    let signature = image.windows(3).position(|bytes| bytes == b"MAM").expect("an application page");
    image[signature + 20] ^= 1;
    assert_eq!(status(&image), "partial");
}
