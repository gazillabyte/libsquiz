// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
//! Print the JSON for a raw cartridge memory file, or for standard input.
use std::io::{Read, Write};
use std::process::ExitCode;

fn run(path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut image = Vec::new();
    if path == "-" {
        std::io::stdin().read_to_end(&mut image)?;
    } else {
        image = std::fs::read(path)?;
    }
    std::io::stdout().write_all(squiz_rust::cm_to_json(&image)?.as_bytes())?;
    Ok(())
}

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [path] = arguments.as_slice() else {
        eprintln!("Usage: squiz-json FILE\nConvert raw LTO cartridge memory to JSON. Use - for standard input.");
        return ExitCode::from(2);
    };
    match run(path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("squiz-json: {path}: {error}");
            ExitCode::FAILURE
        }
    }
}
