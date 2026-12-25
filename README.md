# libsquiz

libsquiz converts the raw memory of an LTO cartridge chip (cartridge memory, or CM) to Squiz JSON, and checks that a JSON report is valid. It is written in Rust and can also be called from C and C++.

It is a port of the C++ `squiz::CmDecoder` class in [LTO Squiz](https://github.com/gazillabyte/lto-squiz/tree/main/libsquiz), and gives the same JSON for the same image. The library only works on bytes that you give it. It does not read devices, files or the network.

| Task | Rust | C |
| --- | --- | --- |
| Convert CM to JSON | `cm_to_json`, `decode` | `squiz_rust_cm_to_json_v1` |
| Create a complete `.squiz` report | `create_report` | `squiz_rust_create_report_v1` |
| Validate a report | `parse_report` | `squiz_rust_validate_report_v1` |
| Find how many bytes to read from a chip | `raw_image_size` | `squiz_rust_raw_image_size_v1` |

[docs/json.md](docs/json.md) describes every JSON field.

## Use it from Rust

```toml
[dependencies]
squiz_rust = { package = "libsquiz", git = "https://github.com/gazillabyte/libsquiz" }
```

Convert an image to the fields recorded on the chip. The same image always gives the same text:

```rust
let image = std::fs::read("cartridge.cm")?;
let json = squiz_rust::cm_to_json(&image)?;
```

`decode` returns the same fields as a `serde_json::Value`.

Create a report, which adds a `metadata` section with a new event UUID and the current time:

```rust
use squiz_rust::{create_report, Observation, ReadStatus, ReportMetadata, Transport};

let mut metadata = ReportMetadata::new("Kmoon ACR122", "1.0"); // Scanner and schema version.
metadata.transport = Transport::Rfid;
metadata.read_status = ReadStatus::Complete;
metadata.cm_updated = Observation::False;
metadata.leader_loaded = Observation::Inapplicable;
let report = create_report(&image, &metadata, None)?;
```

After a verified update of the same chip, pass the earlier report as the last argument to keep its event UUID and time. The chip ID, serial number and scanner must match.

Validate a report that you received:

```rust
let report = squiz_rust::parse_report(&bytes)?;
println!("{}", report["tape"]["cm"]["chipid"]);
```

The features of `serde_json` are shared by a whole build, so using this library makes `serde_json` objects keep their insertion order throughout your program.

## Use it from C or C++

```sh
cargo build --release
cc -Iinclude examples/convert.c -Ltarget/release -lsquiz_rust -o convert
LD_LIBRARY_PATH=target/release ./convert cartridge.cm
```

The build produces a shared library (`libsquiz_rust.so` or `squiz_rust.dll`) and a static one. [include/squiz/rust_ffi.h](include/squiz/rust_ffi.h) documents the functions, and [examples/convert.c](examples/convert.c) is a complete program. Release returned text with `squiz_rust_free_string_v1`.

The names and behaviour of the two functions that LTO Squiz already calls, `squiz_rust_validate_report_v1` and `squiz_rust_raw_image_size_v1`, are unchanged.

## Use it from the command line

```sh
cargo run --release -- cartridge.cm   # or - for standard input
```

`squiz-json` prints the fields recorded on the chip, and exits with status 1 if it refuses the image.

## What it accepts

The image must be the complete chip, in RF memory order and starting with its header, whether it was read by RFID or through a tape drive. LTO-1 to LTO-10 sizes are supported:

| Chip | Image size in bytes |
| --- | --- |
| 4 KiB | 4,096 |
| 8 KiB | 8,160 |
| 16 KiB | 16,320 |
| 32 KiB, LTO-9 | 32,640 |
| 32 KiB, LTO-10 | 32,736 |

To size a read, call `raw_image_size` with at least the first 32 bytes. For a 32 KiB chip it answers 32,640; read that much and call it again, because only the checked manufacturer page tells LTO-9 from LTO-10.

An image is refused if its header check byte, chip type or size is wrong. A 32 KiB image is also refused if its manufacturer page is damaged, because its size cannot then be confirmed. Otherwise each page is used only if its own check bytes are right, and anything missing or damaged is left out of the JSON rather than guessed. If the chip lists an application page that cannot be used, `create_report` changes a `complete` read status to `partial`.

## What validation checks

`parse_report` checks the outline of a report: its identity and time, a chip ID of eight uppercase hexadecimal digits, and the types of the main sections. Unknown extra fields are allowed. It does not check every field, and does not prove that a report is authentic.

## What stays in the C++ library

- Parsing SCSI `READ ATTRIBUTE` responses and decoding them by partition.
- Encoding Squiz records and planning or making updates to the chip.

## Development

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo doc --open
```

The images in `tests/data` are generated and hold no real cartridge's memory. The JSON beside each one was written by the C++ library, version 1.0.7. Do not commit images or reports of real cartridges.

## License

MIT, see [LICENSE](LICENSE). The page layouts are adapted from LTO-CM-Analyzer, whose MIT notices are in [licenses](licenses).
