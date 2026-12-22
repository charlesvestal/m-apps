// SPDX-License-Identifier: MPL-2.0
// Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
// Copyright (C) 2026 Charles Vestal
//! The FM-1's buttons, their lights and its knobs, a column at each tick, so that a turn is counted while the card is written or the
//! screen drawn. The pins, the maps and the knobs' decoding are felucca-bsp's (boards/fm1/fm1_input.h; MPL-2.0).
use core::sync::atomic::{AtomicI32, AtomicU32, Ordering::Relaxed};
#[cfg(target_arch = "pi32v2")]
use kit::hw::gpio;
use kit::keys::{FM_COLUMNS as COLUMNS, FM_MAP, PIANO};

/// Buttons and piano keys, as bits: the ids of kit::keys::FM_MAP.
pub const OCT_DOWN: u64 = 1 << 0;
pub const OCT_UP: u64 = 1 << 1;
pub const SEL: u64 = 1 << 3;
pub const HOME: u64 = 1 << 8;
pub const SAVE: u64 = 1 << 9;
pub const SEQ: u64 = 1 << 11;
pub const PLAY: u64 = 1 << 12;
pub const REC: u64 = 1 << 13;
/// The keyboard's lowest and highest keys, and all of it.
const FIRST_KEY: u32 = 14;
pub const LOW_KEY: u64 = 1 << FIRST_KEY;
pub const HIGH_KEY: u64 = LOW_KEY << (PIANO - 1);
pub const PIANO_KEYS: u64 = 2 * HIGH_KEY - LOW_KEY;
const IDS: usize = (FIRST_KEY + PIANO) as usize;

/// The piano keys in a set, F3 the lowest bit.
pub fn piano(set: u64) -> u32 {
    (set >> FIRST_KEY) as u32
}

pub const KNOBS: usize = 4;
/// Knobs 1 to 4: the columns of A and B, and their row.
const WIRES: [(usize, usize, u32); KNOBS] = [(8, 9, 1), (8, 9, 0), (6, 7, 0), (4, 5, 0)];
/// Frames open in a row for a release.
const RELEASE: u8 = 8;

/// One knob's quadrature: clicks come out on the rest state, with a lost transition or two forgiven.
#[derive(Clone, Copy)]
pub struct Knob {
    last: u8,
    rest: u8,
    sub: i8,
}

impl Knob {
    pub const fn new() -> Knob {
        Knob { last: 0xff, rest: 0, sub: 0 }
    }

    /// The state now, 0 to 3: how many clicks it finished, clockwise positive.
    pub fn step(&mut self, now: u8) -> i32 {
        if self.last == 0xff {
            (self.last, self.rest) = (now, now);
        }
        if now == self.last {
            return 0;
        }
        let i = self.last << 2 | now;
        self.last = now;
        self.sub += if 0x4182u32 >> i & 1 != 0 {
            1
        } else if 0x2814u32 >> i & 1 != 0 {
            -1
        } else {
            2 * self.sub.signum()
        };
        if self.sub.abs() > 100 {
            self.sub = 0;
        }
        if now != self.rest {
            return 0;
        }
        let n = i32::from(self.sub);
        self.sub = 0;
        if n.abs() >= 2 { n.signum() * ((n.abs() + 2) / 4) } else { 0 }
    }
}

/// The tick's own.
pub struct Panel {
    column: usize,
    raw: [u8; COLUMNS],
    knobs: [Knob; KNOBS],
    open: [u8; IDS],
    held: u64,
}

/// A set that the tick and the main loop share, in halves.
struct Shared([AtomicU32; 2]);

impl Shared {
    const fn new() -> Shared {
        Shared([const { AtomicU32::new(0) }; 2])
    }

    fn get(&self) -> u64 {
        u64::from(self.0[1].load(Relaxed)) << 32 | u64::from(self.0[0].load(Relaxed))
    }

    fn set(&self, v: u64) {
        self.0[0].store(v as u32, Relaxed);
        self.0[1].store((v >> 32) as u32, Relaxed);
    }
}

/// The buttons lit, and those that glow.
static LIT: Shared = Shared::new();
static GLOW: Shared = Shared::new();
static PRESSED: Shared = Shared::new();
static HELD: Shared = Shared::new();
static TURNS: [AtomicI32; KNOBS] = [const { AtomicI32::new(0) }; KNOBS];

/// The buttons pressed since the last call.
pub fn pressed() -> u64 {
    kit::tick::alone(|| {
        let p = PRESSED.get();
        PRESSED.set(0);
        p
    })
}

/// The buttons down now.
pub fn held() -> u64 {
    kit::tick::alone(|| HELD.get())
}

/// Lights some buttons, and lets others glow: the ones that do something now.
pub fn lights(lit: u64, glow: u64) {
    kit::tick::alone(|| {
        LIT.set(lit);
        GLOW.set(glow);
    });
}

/// The rows of the buttons in `set` in a column, as bits: PA5 is bit 1, and PA8 bit 4.
pub fn rows(set: u64, column: usize) -> u32 {
    let mut rows = 0;
    for (i, ids) in FM_MAP.iter().enumerate() {
        // Past the ids there's no button.
        if set >> (ids[column] & 63) & 1 != 0 {
            rows |= 2 << i;
        }
    }
    rows
}

/// Clicks since the last call, clockwise positive.
pub fn turned(knob: usize) -> i32 {
    kit::tick::alone(|| {
        let n = TURNS[knob].load(Relaxed);
        TURNS[knob].store(0, Relaxed);
        n
    })
}

/// For the test build: a button pressed and a knob turned, as if by hand, and what the unit's own were.
#[cfg(sampler_test)]
static HARDWARE: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

#[cfg(sampler_test)]
pub fn inject(button: u64) {
    kit::tick::alone(|| PRESSED.set(PRESSED.get() | button));
}

#[cfg(sampler_test)]
pub fn turn(knob: usize, clicks: i32) {
    kit::tick::alone(|| TURNS[knob].store(TURNS[knob].load(Relaxed) + clicks, Relaxed));
}

#[cfg(sampler_test)]
pub fn hardware() -> (u32, u32) {
    (HARDWARE[0].load(Relaxed), HARDWARE[1].load(Relaxed))
}

impl Panel {
    /// All zeros but the knobs, which are known at the first frame.
    pub const fn new() -> Panel {
        // Held to start with, so that what opened the app isn't a press.
        Panel { column: 0, raw: [0; COLUMNS], knobs: [Knob::new(); KNOBS], open: [0; IDS], held: u64::MAX }
    }

    /// The rows as inputs with pull-ups. After board_init(), which has the rest.
    #[cfg(target_arch = "pi32v2")]
    pub fn start(&mut self) {
        for pin in [0, 5, 6, 7, 8] {
            kit::platform::gpio_input(0, pin, true, false);
        }
        for (port, pin) in LINES {
            gpio(port, 0x18).set(1 << pin);
            gpio(port, 0x1c).set(1 << pin);
        }
        shift(0);
        latch();
    }

    /// Reads the column chosen at the last tick, and chooses the next. A lit button's light is on from one tick to the
    /// next, once every 11, and a glowing one's only while the next column is shifted in, as fm1_input.h does it.
    #[cfg(target_arch = "pi32v2")]
    pub fn tick(&mut self) {
        lines(0);
        kit::platform::settle(8);
        let a = gpio(0, 4).read();
        lines(rows(LIT.get() | GLOW.get(), self.column));
        self.raw[self.column] = (!(a & 1 | a >> 4 & 0x1e) & 0x1f) as u8;
        self.column += 1;
        let whole = self.column == COLUMNS;
        if whole {
            self.column = 0;
        }
        shift(self.column);
        lines(0);
        latch();
        lines(rows(LIT.get(), self.column));
        if whole {
            self.frame();
        }
    }

    fn frame(&mut self) {
        let mut down = 0;
        for (i, ids) in FM_MAP.iter().enumerate() {
            for (raw, &id) in self.raw.iter().zip(ids) {
                if raw >> (i + 1) & 1 != 0 && usize::from(id) < IDS {
                    down |= 1u64 << id;
                }
            }
        }
        for (id, open) in self.open.iter_mut().enumerate() {
            let m = 1u64 << id;
            if down & m != 0 {
                *open = 0;
                if self.held & m == 0 {
                    self.held |= m;
                    #[cfg(sampler_test)]
                    {
                        HARDWARE[0].store(HARDWARE[0].load(Relaxed) + 1, Relaxed);
                        HARDWARE[1].store(HARDWARE[1].load(Relaxed) | m as u32, Relaxed);
                    }
                    PRESSED.set(PRESSED.get() | m);
                }
            } else if self.held & m != 0 {
                *open += 1;
                if *open >= RELEASE {
                    *open = 0;
                    self.held &= !m;
                }
            }
        }
        HELD.set(self.held);
        for ((knob, (a, b, row)), turns) in self.knobs.iter_mut().zip(WIRES).zip(&TURNS) {
            let n = knob.step((self.raw[a] >> row & 1) << 1 | self.raw[b] >> row & 1);
            if n != 0 {
                turns.store(turns.load(Relaxed) + n, Relaxed);
            }
        }
    }
}

/// The lights' lines: rows PA5 to PA8's.
#[cfg(target_arch = "pi32v2")]
const LINES: [(u32, u32); 4] = [(0, 9), (0, 10), (7, 6), (7, 9)];

#[cfg(target_arch = "pi32v2")]
fn lines(rows: u32) {
    for (i, (port, pin)) in LINES.into_iter().enumerate() {
        if rows >> (i + 1) & 1 != 0 { gpio(port, 0).set(1 << pin) } else { gpio(port, 0).clear(1 << pin) }
    }
}

/// A column low, into the two 74HC595s (PA4 data, PA3 clock). Their outputs change at latch() (PA1).
#[cfg(target_arch = "pi32v2")]
fn shift(p: usize) {
    let word = 0xffffu32 ^ 1 << p ^ if p < 2 { 1 << (11 + p) } else { 0 };
    let out = gpio(0, 0);
    for i in (0..16).rev() {
        // A read and a write for each edge: with writes alone the edges are too short for the 595s.
        if word >> i & 1 != 0 { out.set(1 << 4) } else { out.clear(1 << 4) }
        out.set(1 << 3);
        out.clear(1 << 3);
    }
}

#[cfg(target_arch = "pi32v2")]
fn latch() {
    let out = gpio(0, 0);
    out.set(1 << 1);
    out.clear(1 << 1);
}
