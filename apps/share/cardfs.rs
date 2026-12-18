// SPDX-License-Identifier: MPL-2.0
//! The SMB server's files on the card, by path: the kit's (kit/files.rs), with their answers as NTSTATUS. No std: the
//! same file runs on the FM-1 and in the tests.

use crate::smb::{status::*, Fs, Stat, Status};
use kit::fat::files::{Fail, Files, Info};

fn status(f: Fail) -> Status {
    match f {
        Fail::NotFound => OBJECT_NAME_NOT_FOUND,
        Fail::NoPath => OBJECT_PATH_NOT_FOUND,
        Fail::BadName => OBJECT_NAME_INVALID,
        Fail::Exists => OBJECT_NAME_COLLISION,
        Fail::NotEmpty => DIRECTORY_NOT_EMPTY,
        Fail::Full => DISK_FULL,
        Fail::Denied | Fail::Card(_) => ACCESS_DENIED,
    }
}

/// a * b, out of line: an inlined 64-bit multiply among loads can corrupt a register on the AC79 (felucca-bsp
/// docs/CPU.md).
#[inline(never)]
fn mul64(a: u64, b: u64) -> u64 {
    a.wrapping_mul(b)
}

/// Days of y-m-d from a fixed day (the proleptic Gregorian calendar, years from March).
fn civil(y: u32, m: u32, d: u32) -> u32 {
    let (yy, mm) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    yy * 365 + yy / 4 - yy / 100 + yy / 400 + (153 * mm + 2) / 5 + d - 1
}

/// A FAT date and time as a FILETIME (100 ns since 1601), 0 for none.
pub(crate) fn filetime(date: u16, time: u16) -> u64 {
    if date == 0 {
        return 0;
    }
    let y = 1980 + u32::from(date >> 9);
    let m = u32::from((date >> 5) & 15).clamp(1, 12);
    let d = u32::from(date & 31).max(1);
    let days = civil(y, m, d) - civil(1601, 1, 1);
    // In 32 bits (at most 115,442) and widened after: an inline 64-bit multiply can corrupt registers on this CPU.
    let secs = u32::from(time >> 11) * 3600 + u32::from((time >> 5) & 63) * 60 + u32::from(time & 31) * 2;
    mul64(mul64(u64::from(days), 86400) + u64::from(secs), 10_000_000)
}

fn stat_of(i: &Info, id: u64) -> Stat {
    Stat { dir: i.folder, size: u64::from(i.size), time: filetime(i.date, i.time), id }
}

/// A path's number for the client (FileId / IndexNumber): FNV-1a of it, as FAT has no inode numbers.
fn id_of(path: &str, leaf: &str) -> u64 {
    let mut h: u32 = 0x811c_9dc5;
    for &c in path.as_bytes().iter().chain(b"/").chain(leaf.as_bytes()) {
        h = (h ^ u32::from(c.to_ascii_lowercase())).wrapping_mul(0x0100_0193);
    }
    u64::from(h) | 1 << 32
}

/// The card, mounted ([`Files::mount`]) by whoever runs the server.
pub struct CardFs(pub Files);

impl Fs for CardFs {
    fn stat(&mut self, path: &str) -> Result<Stat, Status> {
        Ok(stat_of(&self.0.info(path).map_err(status)?, id_of(path, "")))
    }

    fn list(&mut self, path: &str, cursor: &mut u32, each: &mut dyn FnMut(&str, &Stat) -> bool) -> Result<(), Status> {
        let mut name = [0u8; 260];
        while let Some((n, info)) = self.0.list(path, *cursor, &mut name).map_err(status)? {
            // (A name too long for a path here is left out.)
            if let Some(leaf) = core::str::from_utf8(&name[..n]).ok().filter(|l| !l.is_empty())
                && !each(leaf, &stat_of(&info, id_of(path, leaf)))
            {
                return Ok(());
            }
            *cursor += 1;
        }
        Ok(())
    }

    fn read(&mut self, path: &str, offset: u64, to: &mut [u8]) -> Result<usize, Status> {
        let Ok(offset) = u32::try_from(offset) else { return Ok(0) };
        self.0.read(path, offset, to).map_err(status)
    }

    fn write(&mut self, path: &str, offset: u64, from: &[u8]) -> Result<(), Status> {
        let offset = u32::try_from(offset).map_err(|_| DISK_FULL)?;
        self.0.write(path, offset, from).map_err(status)
    }

    fn create(&mut self, path: &str, dir: bool) -> Result<(), Status> {
        #[cfg(share_leave)]
        if !dir && path.eq_ignore_ascii_case("LEAVE") {
            crate::LEAVE_ASKED.set(true);
            return Err(ACCESS_DENIED);
        }
        self.0.create(path, dir).map_err(status)
    }

    fn truncate(&mut self, path: &str, size: u64) -> Result<(), Status> {
        let size = u32::try_from(size).map_err(|_| DISK_FULL)?;
        self.0.truncate(path, size).map_err(status)
    }

    fn remove(&mut self, path: &str) -> Result<(), Status> {
        self.0.remove(path).map_err(status)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), Status> {
        self.0.rename(from, to).map_err(status)
    }

    fn space(&mut self) -> (u64, u64) {
        let (total, free) = self.0.space().unwrap_or((0, 0));
        (mul64(u64::from(total), 1024), mul64(u64::from(free), 1024))
    }

    fn flush(&mut self) {
        let _ = self.0.flush();
    }
}
