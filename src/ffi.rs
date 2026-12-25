// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
//! The C interface. `include/squiz/rust_ffi.h` documents each function.
use crate::{
    cm_to_json, create_report, parse_report, raw_image_size, Observation, ReadStatus, ReportMetadata, Transport,
};
use std::ffi::{c_char, CStr, CString};
use std::{error::Error, panic, ptr, slice};

type Outcome = Result<Option<String>, Box<dyn Error>>;

/// Caller memory, or nothing if the pointer and length cannot be a slice.
unsafe fn borrow<'a>(input: *const u8, len: usize) -> Option<&'a [u8]> {
    if len == 0 {
        return Some(&[]);
    }
    (!input.is_null() && len <= isize::MAX as usize).then(|| unsafe { slice::from_raw_parts(input, len) })
}

/// Run one operation: 0 for success, 1 if it refuses the data, 2 on a panic.
/// Text goes to `output`, and the reason for a failure to `error`.
unsafe fn finish(
    operation: impl FnOnce() -> Outcome + panic::UnwindSafe,
    output: *mut *mut c_char,
    error: *mut u8,
    error_capacity: usize,
) -> i32 {
    // JSON text escapes NUL, so CString::new cannot fail on it.
    let result = panic::catch_unwind(|| {
        operation().and_then(|text| Ok(text.map(CString::new).transpose()?)).map_err(|error| error.to_string())
    });
    let (status, message) = match result {
        Ok(Ok(text)) => {
            if let Some(text) = text {
                unsafe { output.write(text.into_raw()) };
            }
            (0, String::new())
        }
        Ok(Err(message)) => (1, message),
        Err(_) => (2, "Internal Rust library error".to_owned()),
    };
    if error_capacity != 0 {
        let mut count = message.len().min(error_capacity - 1);
        while !message.is_char_boundary(count) {
            count -= 1;
        }
        unsafe {
            ptr::copy_nonoverlapping(message.as_ptr(), error, count);
            error.add(count).write(0);
        }
    }
    status
}

fn bad_buffer(error: *mut u8, error_capacity: usize) -> bool {
    (error.is_null() && error_capacity != 0) || error_capacity > isize::MAX as usize
}

/// Validate a JSON report.
///
/// # Safety
/// The caller must provide readable input and writable error buffers of the
/// specified sizes. The buffers must not overlap.
#[no_mangle]
pub unsafe extern "C" fn squiz_rust_validate_report_v1(
    input: *const u8,
    len: usize,
    error: *mut u8,
    error_capacity: usize,
) -> i32 {
    let bytes = match unsafe { borrow(input, len) } {
        Some(bytes) if !bad_buffer(error, error_capacity) => bytes,
        _ => return 2,
    };
    let operation = || {
        parse_report(bytes)?;
        Ok(None)
    };
    unsafe { finish(operation, ptr::null_mut(), error, error_capacity) }
}

/// Convert raw CM to the JSON fields recorded on the chip.
///
/// # Safety
/// As for [`squiz_rust_validate_report_v1`], and `output` must be null or
/// writable. Release the text with [`squiz_rust_free_string_v1`].
#[no_mangle]
pub unsafe extern "C" fn squiz_rust_cm_to_json_v1(
    input: *const u8,
    len: usize,
    output: *mut *mut c_char,
    error: *mut u8,
    error_capacity: usize,
) -> i32 {
    if output.is_null() {
        return 2;
    }
    unsafe { output.write(ptr::null_mut()) };
    let bytes = match unsafe { borrow(input, len) } {
        Some(bytes) if !bad_buffer(error, error_capacity) => bytes,
        _ => return 2,
    };
    unsafe { finish(|| Ok(Some(cm_to_json(bytes)?)), output, error, error_capacity) }
}

/// `squiz_rust_report_options_v1` in the header.
#[repr(C)]
pub struct ReportOptions {
    scanner: *const c_char,
    schema_version: *const c_char,
    creator: *const c_char,
    software_version: *const c_char,
    transport: i32,
    read_status: i32,
    cm_updated: i32,
    leader_loaded: i32,
    previous_report: *const u8,
    previous_report_length: usize,
}

unsafe fn metadata(options: &ReportOptions) -> Result<ReportMetadata, Box<dyn Error>> {
    let text = |text: *const c_char| -> Result<Option<String>, Box<dyn Error>> {
        if text.is_null() {
            return Ok(None);
        }
        Ok(Some(unsafe { CStr::from_ptr(text) }.to_str()?.to_owned()))
    };
    let observation = |code| {
        Ok::<_, &str>(match code {
            0 => Observation::Unknown,
            1 => Observation::False,
            2 => Observation::True,
            3 => Observation::Inapplicable,
            _ => return Err("Invalid observation state"),
        })
    };
    let mut metadata =
        ReportMetadata::new(text(options.scanner)?.unwrap_or_default(), text(options.schema_version)?.unwrap_or_default());
    if let Some(creator) = text(options.creator)? {
        metadata.creator = creator;
    }
    metadata.software_version = text(options.software_version)?.unwrap_or_default();
    metadata.transport = match options.transport {
        0 => Transport::Unknown,
        1 => Transport::Rfid,
        2 => Transport::Scsi,
        _ => return Err("Invalid scan transport".into()),
    };
    metadata.read_status = match options.read_status {
        0 => ReadStatus::Unknown,
        1 => ReadStatus::Complete,
        2 => ReadStatus::Partial,
        3 => ReadStatus::Failed,
        _ => return Err("Invalid read status".into()),
    };
    metadata.cm_updated = observation(options.cm_updated)?;
    metadata.leader_loaded = observation(options.leader_loaded)?;
    Ok(metadata)
}

/// Create a complete report from raw CM.
///
/// # Safety
/// As for [`squiz_rust_cm_to_json_v1`]. `options` must point to a filled-in
/// structure whose text pointers are null or NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn squiz_rust_create_report_v1(
    input: *const u8,
    len: usize,
    options: *const ReportOptions,
    output: *mut *mut c_char,
    error: *mut u8,
    error_capacity: usize,
) -> i32 {
    if output.is_null() {
        return 2;
    }
    unsafe { output.write(ptr::null_mut()) };
    if options.is_null() || bad_buffer(error, error_capacity) {
        return 2;
    }
    let options = unsafe { &*options };
    let (Some(bytes), Some(previous)) =
        (unsafe { borrow(input, len) }, unsafe { borrow(options.previous_report, options.previous_report_length) })
    else {
        return 2;
    };
    let operation = panic::AssertUnwindSafe(|| {
        let metadata = unsafe { metadata(options) }?;
        Ok(Some(create_report(bytes, &metadata, Some(previous).filter(|report| !report.is_empty()))?))
    });
    unsafe { finish(operation, output, error, error_capacity) }
}

/// Release text that this library returned. Null is allowed.
///
/// # Safety
/// The text must come from this library, and must not be used afterwards.
#[no_mangle]
pub unsafe extern "C" fn squiz_rust_free_string_v1(text: *mut c_char) {
    if !text.is_null() {
        drop(unsafe { CString::from_raw(text) });
    }
}

/// Get the required image size. Zero indicates an invalid or unsupported header.
///
/// # Safety
/// The caller must supply readable memory for the full length.
#[no_mangle]
pub unsafe extern "C" fn squiz_rust_raw_image_size_v1(input: *const u8, len: usize) -> usize {
    if input.is_null() || len < 32 || len > isize::MAX as usize {
        return 0;
    }
    panic::catch_unwind(|| raw_image_size(unsafe { slice::from_raw_parts(input, len) }).unwrap_or(0))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_arguments_and_truncates_error() {
        let mut error = [0xff; 4];
        assert_eq!(unsafe {
            squiz_rust_validate_report_v1(ptr::null(), 1, ptr::null_mut(), 0)
        }, 2);
        assert_eq!(unsafe {
            squiz_rust_validate_report_v1(b"{".as_ptr(), 1, error.as_mut_ptr(), error.len())
        }, 1);
        assert_eq!(error[3], 0);
    }
    #[test]
    fn returns_text_and_refuses_unknown_states() {
        let mut image = vec![0; 4096];
        image[..8].copy_from_slice(&[1, 2, 3, 4, 4, 4, 0, 1]);
        let mut options = ReportOptions {
            scanner: c"Test".as_ptr(),
            schema_version: c"1.0".as_ptr(),
            creator: ptr::null(),
            software_version: ptr::null(),
            transport: 2,
            read_status: 1,
            cm_updated: 1,
            leader_loaded: 2,
            previous_report: ptr::null(),
            previous_report_length: 0,
        };
        let create = |options: &ReportOptions| {
            let mut output = ptr::null_mut();
            let status = unsafe {
                squiz_rust_create_report_v1(image.as_ptr(), image.len(), options, &mut output, ptr::null_mut(), 0)
            };
            (status, output)
        };
        let (status, output) = create(&options);
        assert_eq!(status, 0);
        let report = parse_report(unsafe { CStr::from_ptr(output) }.to_bytes()).unwrap();
        unsafe { squiz_rust_free_string_v1(output) };
        assert_eq!(report["metadata"]["transport"], "scsi");
        assert_eq!(report["metadata"]["readstatus"], "complete");
        assert_eq!(report["metadata"]["cmupdated"], false);
        assert_eq!(report["metadata"]["leaderloaded"], true);
        options.leader_loaded = 99;
        assert_eq!(create(&options), (1, ptr::null_mut()));
    }
}
