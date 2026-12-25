// Copyright (c) 2026 GazillaByte. SPDX-License-Identifier: MIT
//! Read raw cartridge memory through a SCSI tape drive.
//!
//! Only INQUIRY and READ BUFFER are ever sent. Neither moves the tape, or
//! changes the tape, the chip or the drive's settings.
use crate::cm::{raw_image_size, CmError};
use std::{fmt, io};

/// The largest image that a supported chip can give.
pub const MAX_CM_SIZE: usize = 32736;

/// Raw cartridge memory, and the drive that read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CmReading {
    /// The complete image, as [`crate::create_report`] needs it.
    pub image: Vec<u8>,
    /// The drive's vendor and product, for [`crate::ReportMetadata::scanner`].
    pub scanner: String,
}

/// Why cartridge memory could not be read.
#[derive(Debug)]
pub enum ScsiError {
    /// The operating system could not open the device or send the command.
    Io(io::Error),
    /// There is no known way to read raw CM with this device.
    Unsupported(String),
    /// The device answered with an error. The last three are its sense data.
    Refused { opcode: u8, status: u8, key: u8, asc: u8, ascq: u8 },
    /// The device's answer was incomplete or inconsistent.
    Response(&'static str),
    /// The bytes are not a supported chip.
    Cm(CmError),
}

impl fmt::Display for ScsiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "Cannot use the SCSI device: {error}"),
            Self::Unsupported(device) => write!(
                f,
                "No verified raw CM reader for {device}. Logical MAM attributes cannot identify the chip"
            ),
            Self::Refused { status: 0x18, .. } => f.write_str("The drive is reserved by another host"),
            Self::Refused { status: 0x08, .. } => f.write_str("The drive is busy"),
            Self::Refused { key: 2, asc: 0x3a, .. } => f.write_str("No cartridge is loaded in the drive"),
            Self::Refused { opcode, status, key, asc, ascq } => write!(
                f,
                "SCSI command {opcode:02x}h failed: status {status:02x}h, sense {key:x}/{asc:02x}/{ascq:02x}"
            ),
            Self::Response(message) => f.write_str(message),
            Self::Cm(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ScsiError {}

impl From<io::Error> for ScsiError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<CmError> for ScsiError {
    fn from(error: CmError) -> Self {
        Self::Cm(error)
    }
}

/// What a device answered. Sense data is empty unless the status is an error.
struct Reply {
    status: u8,
    transferred: usize,
    sense: Vec<u8>,
}

/// Sends a command that reads into the buffer.
type Execute<'a> = dyn FnMut(&[u8], &mut [u8]) -> io::Result<Reply> + 'a;

fn sense_codes(sense: &[u8]) -> (u8, u8, u8) {
    match sense.first().map(|code| code & 0x7f) {
        Some(0x70 | 0x71) if sense.len() >= 14 => (sense[2] & 15, sense[12], sense[13]),
        Some(0x72 | 0x73) if sense.len() >= 4 => (sense[1] & 15, sense[2], sense[3]),
        _ => (0, 0, 0),
    }
}

fn request(execute: &mut Execute, cdb: &[u8], size: usize) -> Result<Vec<u8>, ScsiError> {
    let mut data = vec![0; size];
    let reply = execute(cdb, &mut data)?;
    if reply.status != 0 {
        let (key, asc, ascq) = sense_codes(&reply.sense);
        return Err(ScsiError::Refused { opcode: cdb[0], status: reply.status, key, asc, ascq });
    }
    data.truncate(reply.transferred);
    Ok(data)
}

/// The vendor and product of a drive whose raw CM buffer is known.
fn identify(execute: &mut Execute) -> Result<String, ScsiError> {
    const SIZE: u8 = 96;
    let mut attempt = 0;
    let data = loop {
        match request(execute, &[0x12, 0, 0, 0, SIZE, 0], SIZE.into()) {
            // The drive reports an event, such as a new cartridge, only once.
            Err(ScsiError::Refused { status: 2, key: 6, .. }) if attempt < 2 => attempt += 1,
            result => break result?,
        }
    };
    if data.len() < 36 || data[0] & 0xe0 != 0 {
        return Err(ScsiError::Response("The device did not identify itself"));
    }
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim_end_matches([' ', '\0']).to_owned();
    let (vendor, product) = (text(&data[8..16]), text(&data[16..32]));
    let name = format!("{vendor} {product}");
    if data[0] & 31 != 1 || vendor != "IBM" || !product.starts_with("ULT3580") {
        return Err(ScsiError::Unsupported(name));
    }
    Ok(name)
}

fn read_buffer(execute: &mut Execute, id: u8, size: usize) -> Result<Vec<u8>, ScsiError> {
    let [high, low] = (size as u16).to_be_bytes();
    // Do not retry after a unit attention: the cartridge may have changed.
    let data = request(execute, &[0x3c, 2, id, 0, 0, 0, 0, high, low, 0], size)?;
    if data.len() != size {
        return Err(ScsiError::Response("The drive returned incomplete cartridge memory"));
    }
    Ok(data)
}

fn read(execute: &mut Execute) -> Result<CmReading, ScsiError> {
    const CHANGED: ScsiError = ScsiError::Response("Cartridge memory changed while it was being read");
    let scanner = identify(execute)?;
    // IBM LTO SCSI Reference 6.7.2: buffer 20h is another name for 05h. Do not
    // use the end-of-data copy, which is older than the live memory.
    let mut id = 0x05;
    let header = match read_buffer(execute, id, 32) {
        Err(ScsiError::Refused { key: 5, asc: 0x24, .. }) => {
            id = 0x20;
            read_buffer(execute, id, 32)?
        }
        result => result?,
    };
    let mut image = read_buffer(execute, id, raw_image_size(&header)?)?;
    if !image.starts_with(&header) {
        return Err(CHANGED);
    }
    // Only a complete first read can tell that an LTO-10 chip holds more.
    let size = raw_image_size(&image)?;
    if size > image.len() {
        let full = read_buffer(execute, id, size)?;
        if !full.starts_with(&image) {
            return Err(CHANGED);
        }
        image = full;
    }
    Ok(CmReading { image, scanner })
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    use std::ffi::c_void;
    use std::fs::{File, OpenOptions};
    use std::os::fd::{AsFd, AsRawFd};
    use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
    use std::path::Path;

    /// `struct sg_io_hdr` from `scsi/sg.h`.
    #[repr(C)]
    struct SgIo {
        interface_id: i32,
        direction: i32,
        cdb_len: u8,
        sense_capacity: u8,
        iovec_count: u16,
        data_len: u32,
        data: *mut c_void,
        cdb: *const u8,
        sense: *mut u8,
        timeout: u32,
        flags: u32,
        pack_id: i32,
        user: *mut c_void,
        status: u8,
        masked_status: u8,
        message_status: u8,
        sense_len: u8,
        host_status: u16,
        driver_status: u16,
        residual: i32,
        duration: u32,
        info: u32,
    }

    fn execute(fd: i32, cdb: &[u8], data: &mut [u8]) -> io::Result<Reply> {
        const SG_IO: u64 = 0x2285;
        const FROM_DEVICE: i32 = -3;
        const DRIVER_SENSE: u16 = 8;
        let mut sense = [0u8; 64];
        // SAFETY: every field is an integer or a pointer that may be null.
        let mut io: SgIo = unsafe { std::mem::zeroed() };
        io.interface_id = i32::from(b'S');
        io.direction = FROM_DEVICE;
        io.cdb_len = cdb.len() as u8;
        io.sense_capacity = sense.len() as u8;
        io.data_len = data.len() as u32;
        io.data = data.as_mut_ptr().cast();
        io.cdb = cdb.as_ptr();
        io.sense = sense.as_mut_ptr();
        io.timeout = 60_000;
        // SAFETY: the pointers above are valid, with those lengths, for the call.
        if unsafe { libc::ioctl(fd, SG_IO as _, &mut io) } < 0 {
            return Err(io::Error::last_os_error());
        }
        if io.status == 0 && (io.host_status != 0 || !matches!(io.driver_status & 15, 0 | DRIVER_SENSE)) {
            let (host, driver) = (io.host_status, io.driver_status);
            return Err(io::Error::other(format!("transport error (host {host:#x}, driver {driver:#x})")));
        }
        let transferred = usize::try_from(io.residual).ok().and_then(|residual| data.len().checked_sub(residual));
        Ok(Reply {
            status: io.status,
            transferred: transferred.ok_or_else(|| io::Error::other("invalid transfer length"))?,
            sense: sense[..usize::from(io.sense_len).min(sense.len())].to_vec(),
        })
    }

    /// Read the raw memory of the cartridge that is loaded in an open drive.
    ///
    /// The descriptor may be of the tape device (`/dev/nst0`) or its generic
    /// device (`/dev/sg0`), and stays open. A tape device needs
    /// `CAP_SYS_RAWIO`. Do not use the drive for anything else during the call.
    pub fn read_cm(drive: impl AsFd) -> Result<CmReading, ScsiError> {
        let fd = drive.as_fd().as_raw_fd();
        read(&mut |cdb, data| execute(fd, cdb, data))
    }

    /// Open a drive, such as `/dev/sg0` or `/dev/nst0`, and use [`read_cm`].
    ///
    /// Refuses a drive that another cooperating program has locked, and a tape
    /// device that rewinds when it is closed, such as `/dev/st0`.
    pub fn read_cm_from_path(path: impl AsRef<Path>) -> Result<CmReading, ScsiError> {
        let path = path.as_ref();
        // Check before opening, because closing is what rewinds the tape.
        let rewinds = |file: std::fs::Metadata| {
            let device = file.rdev();
            file.file_type().is_char_device() && libc::major(device) == 9 && libc::minor(device) & 0x80 == 0
        };
        if rewinds(std::fs::metadata(path)?) {
            let message = "this device rewinds the tape when closed; use /dev/nst or /dev/sg instead";
            return Err(io::Error::new(io::ErrorKind::InvalidInput, message).into());
        }
        let file: File = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)?;
        // SAFETY: the descriptor is open. Closing it releases the lock.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let error = io::Error::last_os_error();
            return Err(match error.kind() {
                io::ErrorKind::WouldBlock => io::Error::new(error.kind(), "another program has locked the drive"),
                _ => error,
            }
            .into());
        }
        read_cm(&file)
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::fs::OpenOptions;
    use std::os::windows::{
        fs::OpenOptionsExt,
        io::{AsHandle, AsRawHandle},
    };
    use std::path::Path;
    use std::ptr::null;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Storage::IscsiDisc::{
        IOCTL_SCSI_GET_ADDRESS, IOCTL_SCSI_PASS_THROUGH_DIRECT, SCSI_ADDRESS, SCSI_IOCTL_DATA_IN,
        SCSI_PASS_THROUGH_DIRECT,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;

    #[repr(C)]
    struct Packet {
        pass: SCSI_PASS_THROUGH_DIRECT,
        padding: u32,
        sense: [u8; 64],
    }

    /// Direct transfers need an aligned buffer. A page suits every adapter.
    #[derive(Clone, Copy)]
    #[repr(C, align(4096))]
    struct Page([u8; 4096]);

    /// Run a control code whose input and output are the same structure.
    fn control<T>(handle: HANDLE, code: u32, input: bool, value: &mut T) -> io::Result<()> {
        let size = size_of::<T>() as u32;
        let pointer: *mut T = value;
        let mut returned = 0;
        // SAFETY: the pointer is valid for `size` bytes, and T is a C structure.
        let done = unsafe {
            DeviceIoControl(
                handle,
                code,
                if input { pointer.cast_const().cast() } else { null() },
                if input { size } else { 0 },
                pointer.cast(),
                size,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if done == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn execute(handle: HANDLE, address: &SCSI_ADDRESS, cdb: &[u8], data: &mut [u8]) -> io::Result<Reply> {
        let mut buffer = vec![Page([0; 4096]); data.len().div_ceil(4096)];
        // SAFETY: every field is an integer, an array or a pointer that may be null.
        let mut packet: Packet = unsafe { std::mem::zeroed() };
        packet.pass.Length = size_of::<SCSI_PASS_THROUGH_DIRECT>() as u16;
        packet.pass.PathId = address.PathId;
        packet.pass.TargetId = address.TargetId;
        packet.pass.Lun = address.Lun;
        packet.pass.CdbLength = cdb.len() as u8;
        packet.pass.Cdb[..cdb.len()].copy_from_slice(cdb);
        packet.pass.SenseInfoLength = packet.sense.len() as u8;
        packet.pass.SenseInfoOffset = std::mem::offset_of!(Packet, sense) as u32;
        packet.pass.DataIn = SCSI_IOCTL_DATA_IN as u8;
        packet.pass.DataTransferLength = data.len() as u32;
        packet.pass.DataBuffer = buffer.as_mut_ptr().cast();
        packet.pass.TimeOutValue = 60;
        control(handle, IOCTL_SCSI_PASS_THROUGH_DIRECT, true, &mut packet)?;
        let transferred = packet.pass.DataTransferLength as usize;
        let sense = packet.sense.get(..packet.pass.SenseInfoLength.into());
        let (Some(target), Some(sense)) = (data.get_mut(..transferred), sense) else {
            return Err(io::Error::other("invalid transfer length"));
        };
        let received = buffer.iter().flat_map(|page| &page.0);
        target.iter_mut().zip(received).for_each(|(target, byte)| *target = *byte);
        Ok(Reply { status: packet.pass.ScsiStatus, transferred, sense: sense.to_vec() })
    }

    /// Read the raw memory of the cartridge that is loaded in an open drive.
    ///
    /// The handle needs read and write access, and stays open. Do not use the
    /// drive for anything else during the call.
    pub fn read_cm(drive: impl AsHandle) -> Result<CmReading, ScsiError> {
        let handle: HANDLE = drive.as_handle().as_raw_handle();
        // SAFETY: every field is an integer.
        let mut address: SCSI_ADDRESS = unsafe { std::mem::zeroed() };
        address.Length = size_of::<SCSI_ADDRESS>() as u32;
        if control(handle, IOCTL_SCSI_GET_ADDRESS, false, &mut address).is_err() {
            // SAFETY: as above. Drivers without addresses ignore them.
            address = unsafe { std::mem::zeroed() };
        }
        read(&mut |cdb, data| execute(handle, &address, cdb, data))
    }

    /// Open a drive, such as `\\.\Tape0`, exclusively and use [`read_cm`].
    /// This usually needs an elevated program.
    pub fn read_cm_from_path(path: impl AsRef<Path>) -> Result<CmReading, ScsiError> {
        read_cm(OpenOptions::new().read(true).write(true).share_mode(0).open(path)?)
    }
}

#[cfg(any(target_os = "linux", windows))]
pub use native::{read_cm, read_cm_from_path};

#[cfg(test)]
mod tests {
    use super::*;

    /// A drive that answers from an image, as `tests/scsi_cli_tests.cpp` of
    /// LTO Squiz models it.
    struct Drive {
        product: &'static [u8; 24],
        image: Vec<u8>,
        alias: bool,
        attention: u8,
        short: usize,
        change_after: usize,
        commands: Vec<(u8, usize)>,
    }

    impl Drive {
        fn new(name: &str) -> Self {
            let path = format!("{}/tests/data/{name}.cm", env!("CARGO_MANIFEST_DIR"));
            Self {
                product: b"IBM     ULT3580-HH5     ",
                image: std::fs::read(path).unwrap(),
                alias: false,
                attention: 0,
                short: 0,
                change_after: usize::MAX,
                commands: Vec::new(),
            }
        }

        fn error(key: u8, asc: u8) -> Reply {
            let mut sense = vec![0; 18];
            (sense[0], sense[2], sense[12]) = (0x70, key, asc);
            Reply { status: 2, transferred: 0, sense }
        }

        fn execute(&mut self, cdb: &[u8], data: &mut [u8]) -> Reply {
            if cdb[0] == 0x12 {
                if self.attention > 0 {
                    self.attention -= 1;
                    return Self::error(6, 0x28);
                }
                assert_eq!(cdb, [0x12, 0, 0, 0, 96, 0]);
                data[0] = 1;
                data[8..32].copy_from_slice(self.product);
                return Reply { status: 0, transferred: 36, sense: vec![] };
            }
            let size = data.len();
            assert_eq!(cdb, [0x3c, 2, cdb[2], 0, 0, 0, 0, (size >> 8) as u8, size as u8, 0]);
            self.commands.push((cdb[2], size));
            if self.image.is_empty() {
                return Self::error(2, 0x3a);
            }
            if self.alias && cdb[2] == 5 {
                return Self::error(5, 0x24);
            }
            if self.commands.len() > self.change_after {
                // Another chip, whose own check byte is right.
                self.image[0] ^= 1;
                self.image[4] ^= 1;
                self.change_after = usize::MAX;
            }
            data.copy_from_slice(&self.image[..size]);
            Reply { status: 0, transferred: size - self.short, sense: vec![] }
        }

        fn read(&mut self) -> Result<CmReading, ScsiError> {
            read(&mut |cdb, data| Ok(self.execute(cdb, data)))
        }
    }

    #[test]
    fn reads_every_size() {
        for (name, sizes) in [
            ("synthetic-05", &[32, 4096][..]),
            ("synthetic-03", &[32, 8160]),
            ("synthetic-04", &[32, 16320]),
            ("synthetic-02", &[32, 32640]),
            ("synthetic-01", &[32, 32640, 32736]),
        ] {
            let mut drive = Drive::new(name);
            let reading = drive.read().unwrap();
            assert_eq!(reading.image, drive.image);
            assert_eq!(reading.scanner, "IBM ULT3580-HH5");
            assert_eq!(drive.commands, sizes.iter().map(|&size| (5, size)).collect::<Vec<_>>());
            assert!(reading.image.len() <= MAX_CM_SIZE);
            crate::cm_to_json(&reading.image).unwrap();
        }
    }

    #[test]
    fn uses_the_other_buffer_name() {
        let mut drive = Drive::new("synthetic-05");
        drive.alias = true;
        assert_eq!(drive.read().unwrap().image, drive.image);
        assert_eq!(drive.commands, [(5, 32), (0x20, 32), (0x20, 4096)]);
    }

    #[test]
    fn retries_only_identification() {
        let mut drive = Drive::new("synthetic-05");
        drive.attention = 2;
        assert!(drive.read().is_ok());
        drive.attention = 3;
        assert!(matches!(drive.read(), Err(ScsiError::Refused { key: 6, .. })));
    }

    #[test]
    fn refuses_unknown_drives_before_reading() {
        for product in [b"HP      Ultrium 5-SCSI  ", b"IBM     03592E08        "] {
            let mut drive = Drive::new("synthetic-05");
            drive.product = product;
            assert!(matches!(drive.read(), Err(ScsiError::Unsupported(_))));
            assert!(drive.commands.is_empty());
        }
    }

    #[test]
    fn refuses_short_changed_and_missing_memory() {
        let mut drive = Drive::new("synthetic-05");
        drive.short = 1;
        assert!(matches!(drive.read(), Err(ScsiError::Response(_))));
        for reads in [1, 2] {
            let mut drive = Drive::new("synthetic-01");
            drive.change_after = reads;
            assert!(matches!(drive.read(), Err(ScsiError::Response(_))), "changed after {reads}");
        }
        let mut drive = Drive::new("synthetic-05");
        drive.image[4] ^= 1;
        assert!(matches!(drive.read(), Err(ScsiError::Cm(CmError::InvalidChipId))));
        drive.image.clear();
        assert_eq!(drive.read().unwrap_err().to_string(), "No cartridge is loaded in the drive");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reports_files_that_are_not_drives() {
        assert!(matches!(read_cm_from_path("/dev/null"), Err(ScsiError::Io(_))));
        assert!(matches!(read_cm_from_path("/nonexistent"), Err(ScsiError::Io(_))));
    }
}
