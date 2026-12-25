// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
//! Print the JSON for raw cartridge memory from a file, standard input or a
//! SCSI tape drive.
use std::io::{Read, Write};
use std::process::ExitCode;

const USAGE: &str = "Usage: squiz-json FILE
       squiz-json --drive DEVICE
Convert raw LTO cartridge memory to JSON. Use - for standard input.
DEVICE is a SCSI tape drive with a loaded cartridge, such as /dev/sg0.";

fn load(path: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    if path != "-" {
        return Ok(std::fs::read(path)?);
    }
    let mut image = Vec::new();
    std::io::stdin().read_to_end(&mut image)?;
    Ok(image)
}

#[cfg(any(target_os = "linux", windows))]
fn read_drive(path: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    Ok(squiz_rust::read_cm_from_path(path)?.image)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn read_drive(_: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    Err("reading a drive needs Linux or Windows".into())
}

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let (path, image) = match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--drive", path] => (path, read_drive(path)),
        [path] if path == "-" || !path.starts_with('-') => (path, load(path)),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let print = |image: Vec<u8>| Ok(std::io::stdout().write_all(squiz_rust::cm_to_json(&image)?.as_bytes())?);
    match image.and_then(print) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("squiz-json: {path}: {error}");
            ExitCode::FAILURE
        }
    }
}
