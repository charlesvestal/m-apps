// SPDX-License-Identifier: MIT
//! kit/files.rs on a real card: files written, changed, renamed, cut and read back in a folder of their own,
//! /FILETEST, which it removes at the end. How long the steps took, and how much stack they used, go to the log.
#![no_std]
use kit::fat::files::{Fail, Files};
use kit::{Aligned, Global, app, card, log};

kit::app!(main);

#[allow(dead_code)]
#[path = "../wifi/bsp/fm1_time.rs"]
mod time;

unsafe extern "C" {
    static mut __main_stack_bottom: u32;
}

/// The stack below here marked, to see later how far down it was used.
fn mark_stack() {
    let mut here = 0u32;
    let top = (&raw mut here as usize) - 512;
    let mut p = &raw mut __main_stack_bottom;
    while (p as usize) < top {
        // Safety: the app's own stack, below what's in use.
        unsafe {
            p.write_volatile(0x5aa5_c33c);
            p = p.add(1);
        }
    }
}

fn stack_used(from: usize) -> u32 {
    let mut p = &raw const __main_stack_bottom;
    // Safety: as mark_stack().
    while (p as usize) < from && unsafe { p.read_volatile() } == 0x5aa5_c33c {
        p = unsafe { p.add(1) };
    }
    (from - p as usize) as u32
}

const CHUNK: usize = 16384;
static FILES: Global<Files> = Global::new(Files::new());
static A: Global<Aligned<CHUNK>> = Global::new(Aligned([0; CHUNK]));
static B: Global<Aligned<CHUNK>> = Global::new(Aligned([0; CHUNK]));

fn fill(to: &mut [u8], seed: u32) {
    let mut x = seed.wrapping_mul(0x9e37_79b9) | 1;
    for b in to {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *b = x as u8;
    }
}

struct Test<'a> {
    f: &'a mut Files,
    a: &'a mut [u8; CHUNK],
    b: &'a mut [u8; CHUNK],
    wrong: u32,
}

/// A name with a number in it, built in `to`.
fn numbered<'a>(to: &'a mut [u8; 80], text: &str, n: u32, end: &str) -> &'a str {
    let mut at = 0;
    let digits = [b'0' + (n / 100 % 10) as u8, b'0' + (n / 10 % 10) as u8, b'0' + (n % 10) as u8];
    for s in [text.as_bytes(), &digits, end.as_bytes()] {
        to[at..at + s.len()].copy_from_slice(s);
        at += s.len();
    }
    core::str::from_utf8(&to[..at]).unwrap_or("")
}

impl Test<'_> {
    fn ok(&mut self, what: &str, r: Result<(), Fail>) {
        if let Err(e) = r {
            self.wrong += 1;
            let why = match e {
                Fail::NotFound => "not found",
                Fail::NoPath => "no path",
                Fail::BadName => "bad name",
                Fail::Exists => "exists",
                Fail::NotEmpty => "not empty",
                Fail::Denied => "denied",
                Fail::Full => "full",
                Fail::Card(e) => e,
            };
            log!("WRONG ", what, ": ", why);
        }
    }

    fn that(&mut self, what: &str, so: bool) {
        if !so {
            self.wrong += 1;
            log!("WRONG ", what);
        }
    }

    /// A file of this many chunks written, then read back, `skew` bytes off alignment.
    fn big(&mut self, path: &str, chunks: u32, skew: usize) {
        let n = CHUNK - skew;
        let r = self.f.create(path, false);
        self.ok("create", r);
        let t = now();
        for i in 0..chunks {
            fill(&mut self.a[skew..], i);
            let r = self.f.write(path, i * n as u32, &self.a[skew..]);
            self.ok("write", r);
        }
        let r = self.f.flush().map_err(Fail::Card);
        self.ok("flush", r);
        let wrote = ms(t);
        let t = now();
        let mut good = true;
        for i in 0..chunks {
            good &= self.f.read(path, i * n as u32, &mut self.b[skew..]) == Ok(n);
            fill(&mut self.a[skew..], i);
            good &= self.a[skew..] == self.b[skew..];
        }
        self.that("read back", good);
        let kb = chunks * n as u32 / 1024;
        log!(kb, " KB, skew ", skew as u32, ": written in ", wrote, " ms, read in ", ms(t), " ms (with making the pattern)");
    }

    fn run(&mut self) {
        let free = self.f.space();
        log!("space ", free.map_or(0, |s| s.0), " KB, free ", free.map_or(0, |s| s.1));
        let r = self.f.create("FILETEST", true);
        self.ok("folder", r);
        let t = now();
        for i in 0..8 {
            fill(&mut self.a[..], i);
        }
        log!("(the pattern: ", ms(t) / 8, " ms a chunk)");
        self.big("FILETEST/big file.bin", 128, 0);
        self.big("FILETEST/skewed.bin", 32, 1);

        // Many long names, then each found.
        let mut name = [0u8; 80];
        let t = now();
        for i in 0..100 {
            let p = numbered(&mut name, "FILETEST/Kick hard (take 2) number ", i, ".wav");
            let r = self.f.create(p, false).and_then(|()| self.f.write(p, 0, p.as_bytes()));
            self.ok("small", r);
        }
        log!("100 small files: ", ms(t), " ms");
        let t = now();
        let mut text = [0u8; 80];
        for i in 0..100 {
            let p = numbered(&mut name, "FILETEST/KICK HARD (TAKE 2) NUMBER ", i, ".WAV");
            let n = self.f.read(p, 0, &mut text).unwrap_or(0);
            self.that("small read", n == p.len() && text[..n].eq_ignore_ascii_case(p.as_bytes()));
        }
        log!("read back: ", ms(t), " ms");
        let t = now();
        let (mut n, mut shown) = (0, [0u8; 260]);
        while let Ok(Some(_)) = self.f.list("FILETEST", n, &mut shown) {
            n += 1;
        }
        self.that("list", n == 102);
        log!("listed ", n, ": ", ms(t), " ms");

        // Renamed, moved, cut, grown, and what can't be done.
        let r = self.f.create("FILETEST/inner", true);
        self.ok("inner", r);
        let r = self.f.rename("FILETEST/skewed.bin", "FILETEST/inner/Moved, with a long name 🎵 ąčę.bin");
        self.ok("move", r);
        let moved = "FILETEST/inner/Moved, with a long name 🎵 ąčę.bin";
        fill(&mut self.a[1..], 5);
        let n = self.f.read(moved, 5 * (CHUNK as u32 - 1), &mut self.b[1..]);
        self.that("moved", n == Ok(CHUNK - 1) && self.a[1..] == self.b[1..]);
        let r = self.f.rename("FILETEST/inner", "FILETEST/Outer folder");
        self.ok("folder renamed", r);
        let moved = "FILETEST/Outer folder/Moved, with a long name 🎵 ąčę.bin";
        let r = self.f.truncate(moved, 100_000);
        self.ok("cut", r);
        let so = self.f.info(moved).is_ok_and(|i| i.size == 100_000);
        self.that("size", so);
        let r = self.f.write(moved, 150_000, b"end");
        self.ok("past the end", r);
        let so = self.f.info(moved).is_ok_and(|i| i.size == 150_003);
        self.that("grown", so);
        let so = self.f.create(moved, false) == Err(Fail::Exists);
        self.that("exists", so);
        let so = self.f.remove("FILETEST") == Err(Fail::NotEmpty);
        self.that("not empty", so);
        let so = self.f.rename("FILETEST", "FILETEST/in") == Err(Fail::Denied);
        self.that("into itself", so);

        // All of it removed, and the room back.
        let t = now();
        for i in 0..100 {
            let p = numbered(&mut name, "FILETEST/Kick hard (take 2) number ", i, ".wav");
            let r = self.f.remove(p);
            self.ok("remove", r);
        }
        for p in [moved, "FILETEST/Outer folder", "FILETEST/big file.bin", "FILETEST"] {
            let r = self.f.remove(p);
            self.ok("remove", r);
        }
        let r = self.f.flush().map_err(Fail::Card);
        self.ok("flush", r);
        log!("removed: ", ms(t), " ms");
        let after = self.f.space();
        self.that("space", after == free);
    }
}

fn now() -> u32 {
    time::ticks()
}

fn ms(since: u32) -> u32 {
    now().wrapping_sub(since) / 24_000
}

fn main(lsb_mhz: u32) -> i32 {
    time::init();
    let here = 0u32;
    let from = &raw const here as usize;
    mark_stack();
    // Safety: the only use of them.
    let (f, a, b) = unsafe { (FILES.get(), &mut A.get().0, &mut B.get().0) };
    card::open(lsb_mhz);
    let sectors = card::start_card(lsb_mhz);
    if sectors == 0 {
        card::close();
        log!("no card");
        return 1;
    }
    card::fast(lsb_mhz);
    let mut wrong = 1;
    match f.mount(sectors) {
        Ok(()) => {
            let mut t = Test { f, a, b, wrong: 0 };
            t.run();
            wrong = t.wrong;
        }
        Err(e) => log!("mount: ", e),
    }
    card::finish();
    card::close();
    app::feed();
    log!("stack used below main: ", stack_used(from), " B");
    log!(wrong, " wrong");
    wrong as i32
}
