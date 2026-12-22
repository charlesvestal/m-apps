// SPDX-License-Identifier: MIT
//! What the sampler shows, in the launcher's look: the sound in a card at the top, and below it the level, the time or
//! what the knobs do, always in the same places.
//!
//! What changed is drawn again a strip at a time, as there's no room for a picture of the whole screen beside the ring:
//! `scene` draws all of it, and `Look` says which parts are new. It only draws, so it also draws on a computer
//! (tests/sampler_host.rs).
use crate::take::{COLUMNS, Detail, Edit, Overview, RATE, View, height, share};
use kit::textentry::draw_piano;
use kit::canvas::{BLUE, Canvas, DIM, FAINT, Face, GREEN, Hooks, INK, LINE, N, ORANGE, RED, fit, rgb, text_w};

pub const ROWS: usize = 32;
pub type Strip = Canvas<ROWS>;

const W: i32 = N as i32;
const TRACK: u16 = rgb(214, 224, 236);
const CARD_X: i32 = 12;
const CARD_Y: i32 = 40;
const CARD_W: i32 = 216;
const CARD_H: i32 = 90;
const WAVE_X: i32 = CARD_X + (CARD_W - COLUMNS as i32) / 2;
const WAVE_MID: i32 = CARD_Y + CARD_H / 2;
const WAVE_MOST: u32 = CARD_H as u32 / 2 - 8;
/// Below the card.
const LOW_Y: i32 = 138;
const LOW_H: i32 = 56;
const METER_Y: i32 = LOW_Y + 38;
const METER_H: i32 = 8;
/// The bar that says which part is shown, at the card's foot.
const PART_Y: i32 = CARD_Y + CARD_H - 7;
const PART_LEAST: i32 = 6;
const CELL_W: i32 = CARD_W / 4;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Starting,
    Ready,
    Recording,
    Edit,
    /// The name is typed.
    Naming,
    Saving,
    /// What went wrong, for good.
    Failed(&'static str),
}

#[derive(Clone, Copy)]
pub struct Model<'a> {
    /// The SMK-37, whose buttons have other names.
    pub smk: bool,
    pub state: State,
    pub connected: bool,
    pub streaming: bool,
    /// The loudest just now, 0 to 32768.
    pub level: u32,
    pub overview: &'a Overview,
    pub edit: Edit,
    pub view: View,
    pub detail: &'a Detail,
    /// Where it's being played, in frames.
    pub playing: Option<u32>,
    pub looping: bool,
    pub percent: u32,
    /// The file just saved.
    pub saved: &'a [u8],
    /// The firmware that opened the sampler, and what for; empty when none did.
    pub caller: &'a [u8],
    pub purpose: &'a [u8],
    /// The name as it's typed, whether it's still the one it was given, and what the piano types: its layer, and the
    /// keys held.
    pub name: &'a [u8],
    pub given: bool,
    pub piano: (u32, u32),
    /// What to say, such as an error.
    pub warning: &'static str,
}

/// A line of text made here, cut at its room.
#[derive(Clone, Copy, PartialEq)]
struct Line {
    b: [u8; 40],
    n: usize,
}

impl Line {
    const fn new() -> Line {
        Line { b: [0; 40], n: 0 }
    }

    fn of(s: &[u8]) -> Line {
        Line::new().put(s)
    }

    fn put(mut self, s: &[u8]) -> Line {
        let k = s.len().min(self.b.len() - self.n);
        self.b[self.n..self.n + k].copy_from_slice(&s[..k]);
        self.n += k;
        self
    }

    fn number(self, v: u32) -> Line {
        let line = if v >= 10 { self.number(v / 10) } else { self };
        line.put(&[b'0' + (v % 10) as u8])
    }

    /// Minutes and seconds, with `places` of a second's parts.
    fn time(self, frames: u32, places: u32) -> Line {
        let s = frames / RATE;
        let mut line = self.number(s / 60).put(&[b':', b'0' + (s % 60 / 10) as u8, b'0' + (s % 10) as u8]);
        let mut rest = frames % RATE;
        for i in 0..places {
            if i == 0 {
                line = line.put(b".");
            }
            rest *= 10;
            line = line.put(&[b'0' + (rest / RATE) as u8]);
            rest %= RATE;
        }
        line
    }

    fn text(&self) -> &[u8] {
        &self.b[..self.n]
    }
}

/// What's below the card.
#[derive(Clone, Copy, PartialEq)]
enum Low {
    /// A line, a smaller one, and the level in pixels.
    Words(Line, Line, i32),
    /// What knobs 1 to 4 are at, and how to listen.
    Knobs([Line; 4], Line),
    /// What the piano types: its layer, and the keys held.
    Piano(u32, u32),
}

/// All that decides what's drawn.
#[derive(Clone, Copy, PartialEq)]
struct Shown {
    right: Line,
    right_colour: u16,
    wave: [u8; COLUMNS],
    /// The columns of the start and the end, which can be out of sight.
    kept: (i32, i32),
    editing: bool,
    /// Where what's shown is in the take, and how much of it that is, in pixels. None when it's all of it.
    part: Option<(i32, i32)>,
    cursor: Option<i32>,
    recording: bool,
    middle: Line,
    /// The name being typed, and whether it's still the one it was given.
    name: Option<(Line, bool)>,
    low: Low,
    bar: Line,
    keys: Line,
}

impl Shown {
    /// What a column of the sound looks like: how high, whether it's kept, and whether it's where that starts or ends.
    fn column(&self, i: usize) -> (u8, bool, bool) {
        let x = i as i32;
        let (from, to) = self.kept;
        (self.wave[i], (from..to).contains(&x), x == from || x == to - 1)
    }
}

const KNOBS: [&[u8]; 4] = [b"START", b"END", b"ZOOM", b"SOUND"];

fn shown(m: &Model) -> Shown {
    let frames = m.overview.frames;
    let sound = matches!(m.state, State::Recording | State::Edit | State::Saving) && frames != 0;
    let edit = matches!(m.state, State::Edit | State::Saving);
    let view = if edit { m.view } else { View::whole(frames) };
    let mut wave = [0; COLUMNS];
    if sound {
        let detail = if edit { m.detail.columns(&view) } else { None };
        // As it'll be saved.
        let gain = if edit { m.edit.gain(m.overview.peak(m.edit.start, m.edit.end)) as u32 } else { 4096 };
        for (i, h) in wave.iter_mut().enumerate() {
            let most = match detail {
                Some(d) => u32::from(d[i]),
                None => m.overview.peak(view.at(i), view.at(i + 1).max(view.at(i) + 1)),
            };
            *h = (height(most * (gain >> 4) >> 8) * WAVE_MOST >> 15) as u8;
        }
    }
    // Thousandths of a second, when there's room.
    let places = if frames < 600 * RATE { 3 } else { 2 };
    let (right, right_colour) = match m.state {
        State::Recording => (Line::of(b"Recording"), RED),
        State::Edit | State::Saving | State::Naming => (Line::new().time(m.edit.frames(), places), DIM),
        State::Ready if m.connected => (Line::of(b"USB connected"), GREEN),
        State::Ready => (Line::of(b"No USB sound"), DIM),
        _ => (Line::new(), DIM),
    };
    let middle = match m.state {
        State::Starting => Line::of(b"Starting"),
        State::Ready if !m.connected => Line::of(b"Connect a computer or phone"),
        State::Ready if !m.streaming => {
            Line::of(b"Choose ").put(if m.smk { b"SMK-37" } else { b"FM-1" }).put(b" Sampler as its output")
        }
        State::Ready => Line::of(b"Press REC to record"),
        State::Recording if !m.streaming => Line::of(b"Play something to record"),
        State::Failed(why) => Line::of(why.as_bytes()),
        _ => Line::new(),
    };
    let level = share(CARD_W as u32, height(m.level), 32768) as i32;
    let low = match m.state {
        State::Edit => Low::Knobs([
            Line::new().time(m.edit.start, places),
            Line::new().time(m.edit.end, places),
            Line::new().number(m.view.times()).put(b"x"),
            Line::of(if m.edit.mono { b"Mono" } else { b"Stereo" }),
        ], Line::of(if m.looping { b"SEQ once" } else { b"SEQ loop" }).put(b"   Low key start   High key end")),
        State::Recording => Low::Words(Line::new().time(frames, 1), Line::new(), level),
        State::Naming => Low::Piano(m.piano.0, m.piano.1),
        State::Saving => {
            Low::Words(Line::of(b"Saving"), Line::of(m.purpose), share(CARD_W as u32, m.percent.min(100), 100) as i32)
        }
        State::Ready if !m.saved.is_empty() => Low::Words(Line::of(b"Saved ").put(m.saved), Line::of(b"in samples"), level),
        State::Ready => Low::Words(Line::of(b"Level"), Line::of(m.purpose), level),
        _ => Low::Words(Line::new(), Line::new(), 0),
    };
    let (home, save, sel): (&[u8], &[u8], &[u8]) = if m.smk { (b"< ", b"> ", b"FX ") } else { (b"HOME ", b"SAVE ", b"SEL ") };
    let leave = Line::of(home).put(if m.caller.is_empty() { b"leave" } else { b"back to " }).put(m.caller);
    let (bar, keys) = match m.state {
        State::Ready => (Line::of(b"REC record"), leave),
        State::Recording => (Line::of(b"REC stop"), Line::new()),
        State::Edit => (
            Line::of(if m.playing.is_some() { b"PLAY stop" } else { b"PLAY listen" }).put(b"  REC again"),
            Line::of(sel).put(if m.edit.normalize { b"unnormalize  " } else { b"normalize  " }).put(save).put(b"save"),
        ),
        State::Naming => (Line::of(b"OCT- capitals  OCT+ digits"), Line::of(save).put(b"save  ").put(home).put(b"back")),
        State::Failed(_) => (Line::new(), leave),
        _ => (Line::new(), Line::new()),
    };
    Shown {
        right,
        right_colour,
        wave,
        kept: if edit { (view.column(m.edit.start), view.column(m.edit.end)) } else { (0, COLUMNS as i32) },
        editing: edit,
        part: (view.frames < frames).then(|| {
            let whole = View::whole(frames);
            let from = whole.column(view.from).min(COLUMNS as i32 - PART_LEAST);
            (from, (whole.column(view.from + view.frames) - from).max(PART_LEAST))
        }),
        cursor: m.playing.map(|p| view.column(p)).filter(|c| (0..=COLUMNS as i32).contains(c)),
        recording: m.state == State::Recording,
        middle,
        name: (m.state == State::Naming).then(|| (Line::of(m.name), m.given)),
        low,
        bar: if m.warning.is_empty() { bar } else { Line::of(m.warning.as_bytes()) },
        keys,
    }
}

fn centred<const H: usize>(c: &mut Canvas<H>, x: i32, w: i32, y: i32, face: Face, s: &Line, colour: u16) {
    let mut room = [0; 64];
    let t = fit(face, s.text(), w, &mut room);
    c.text(x + (w - text_w(face, t, 8)) / 2, y, face, t, colour, 8);
}

/// All of the screen, of which the canvas keeps what it's drawing.
fn scene<const H: usize>(c: &mut Canvas<H>, s: &Shown, warned: bool) {
    c.clear(0, 0, W, W);
    c.text(16, 12, Face::Big, b"Sampler", INK, 8);
    c.text(W - 14 - text_w(Face::Small, s.right.text(), 8), 15, Face::Small, s.right.text(), s.right_colour, 8);

    c.card(CARD_X, CARD_Y, CARD_W, CARD_H, 12, false);
    let wave = s.middle.n == 0 && s.name.is_none();
    if wave {
        c.fill(WAVE_X, WAVE_MID, COLUMNS as i32, 1, LINE);
    }
    for (i, &h) in s.wave.iter().enumerate().filter(|_| wave) {
        let (i, h) = (i as i32, i32::from(h));
        let colour = match i {
            _ if s.recording => RED,
            _ if i < s.kept.0 || i >= s.kept.1 => LINE,
            _ => BLUE,
        };
        c.fill(WAVE_X + i, WAVE_MID - h, 1, 2 * h + 1, colour);
    }
    let (top, tall) = (CARD_Y + 6, CARD_H - 12);
    if s.editing {
        for x in [s.kept.0, s.kept.1 - 1] {
            if (0..COLUMNS as i32).contains(&x) {
                c.fill(WAVE_X + x, top, 1, tall, INK);
            }
        }
    }
    if let Some((x, w)) = s.part {
        c.fill(WAVE_X, PART_Y, COLUMNS as i32, 3, TRACK);
        c.fill(WAVE_X + x, PART_Y, w, 3, FAINT);
    }
    if let Some(x) = s.cursor {
        c.fill(WAVE_X + x.min(COLUMNS as i32 - 2), top, 2, tall, ORANGE);
    }
    if let Some((name, given)) = &s.name {
        let mut room = [0; 64];
        let t = fit(Face::Big, name.text(), COLUMNS as i32 - 8, &mut room);
        let w = text_w(Face::Big, t, 8);
        let x = WAVE_X + (COLUMNS as i32 - w) / 2;
        // The name it was given is marked, as what's typed takes its place.
        if *given {
            c.shape(x - 6, WAVE_MID - 26, w + 12, 28, 5, TRACK, 16, 1);
        } else {
            c.fill(x + w + 2, WAVE_MID - 21, 2, 18, BLUE);
        }
        c.text(x, WAVE_MID - 22, Face::Big, t, INK, 8);
        let hint = if *given { &b"Type a name, or keep this one"[..] } else { b"The key marked < deletes" };
        centred(c, WAVE_X, COLUMNS as i32, WAVE_MID + 12, Face::Small, &Line::of(hint), DIM);
    }
    if s.middle.n != 0 {
        centred(c, WAVE_X, COLUMNS as i32, WAVE_MID - 8, Face::Small, &s.middle, INK);
    }

    match &s.low {
        Low::Words(first, second, level) => {
            // Side by side: the second has up to half, and the first the rest.
            let (mut room, mut other) = ([0; 64], [0; 64]);
            let second = fit(Face::Small, second.text(), CARD_W / 2, &mut room);
            let w = text_w(Face::Small, second, 8);
            let first = fit(Face::Big, first.text(), CARD_W - 16 - w, &mut other);
            c.text(CARD_X + 4, LOW_Y + 6, Face::Big, first, INK, 8);
            c.text(CARD_X + CARD_W - 4 - w, LOW_Y + 9, Face::Small, second, DIM, 8);
            c.shape(CARD_X, METER_Y, CARD_W, METER_H, 4, TRACK, 16, 1);
            if *level > 0 {
                let colour = if *level >= CARD_W * 31 / 32 { ORANGE } else { BLUE };
                c.shape(CARD_X, METER_Y, (*level).max(METER_H), METER_H, 4, colour, 16, 1);
            }
        }
        Low::Piano(layer, held) => draw_piano(c, LOW_Y + 4, *layer, *held),
        Low::Knobs(values, listen) => {
            for (i, (name, value)) in KNOBS.iter().zip(values).enumerate() {
                let x = CARD_X + CELL_W * i as i32;
                centred(c, x, CELL_W, LOW_Y + 1, Face::Small, &Line::of(name), DIM);
                centred(c, x, CELL_W, LOW_Y + 17, Face::Small, value, INK);
            }
            centred(c, CARD_X, CARD_W, LOW_Y + 39, Face::Small, listen, FAINT);
        }
    }
    c.draw_bar(s.bar.text(), if warned { RED } else { DIM }, s.keys.text());
}

/// What's on the screen.
pub struct Look {
    last: Option<Shown>,
}

impl Look {
    pub const fn new() -> Look {
        Look { last: None }
    }

    /// What's new since the last call, marked to be drawn.
    fn mark<const H: usize>(&mut self, c: &mut Canvas<H>, m: &Model) -> Shown {
        let new = shown(m);
        match &self.last {
            None => {
                c.forget();
                c.mark(0, 0, W, W);
            }
            Some(old) => {
                if (new.right, new.right_colour) != (old.right, old.right_colour) {
                    c.mark(110, 12, W - 110, 24);
                }
                if (new.editing, new.recording, new.middle, new.name) != (old.editing, old.recording, old.middle, old.name) {
                    c.mark(WAVE_X, CARD_Y + 2, COLUMNS as i32, CARD_H - 4);
                } else {
                    // From the first column that's new to the last.
                    let mut is_new = (0..COLUMNS).filter(|&i| new.column(i) != old.column(i));
                    if let Some(first) = is_new.next() {
                        let last = is_new.next_back().unwrap_or(first);
                        c.mark(WAVE_X + first as i32, CARD_Y + 2, (last - first) as i32 + 1, CARD_H - 4);
                    }
                    if new.part != old.part {
                        c.mark(WAVE_X, PART_Y, COLUMNS as i32, 3);
                    }
                }
                if new.cursor != old.cursor {
                    for x in [old.cursor, new.cursor].into_iter().flatten() {
                        c.mark(WAVE_X + x.min(COLUMNS as i32 - 2), CARD_Y + 6, 2, CARD_H - 12);
                    }
                }
                match (&new.low, &old.low) {
                    (Low::Words(a, b, _), Low::Words(c1, d, _)) if (a, b) == (c1, d) => {
                        if new.low != old.low {
                            c.mark(CARD_X - 2, METER_Y - 2, CARD_W + 4, METER_H + 4);
                        }
                    }
                    (Low::Knobs(a, e), Low::Knobs(b, f)) => {
                        if e != f {
                            c.mark(CARD_X, LOW_Y + 38, CARD_W, LOW_H - 38);
                        }
                        for i in (0..4).filter(|&i| a[i] != b[i]) {
                            c.mark(CARD_X + CELL_W * i as i32, LOW_Y + 16, CELL_W, 20);
                        }
                    }
                    (Low::Words(_, b, _), Low::Words(_, d, _)) if b == d && b.n == 0 => {
                        c.mark(CARD_X, LOW_Y, CARD_W, METER_Y - 2 - LOW_Y);
                        c.mark(CARD_X - 2, METER_Y - 2, CARD_W + 4, METER_H + 4);
                    }
                    (a, b) if a == b => {}
                    // The piano is as wide as the screen.
                    _ => c.mark(0, LOW_Y, W, LOW_H),
                }
                if (new.bar, new.keys) != (old.bar, old.keys) {
                    c.mark(60, kit::canvas::BAR_Y + 1, W - 60, W - kit::canvas::BAR_Y - 1);
                }
            }
        }
        self.last = Some(new);
        new
    }

    /// Draws what changed and sends it, up to the canvas's budget; what's left goes next time.
    pub fn update<const H: usize>(&mut self, c: &mut Canvas<H>, m: &Model, hooks: &mut impl Hooks) {
        let new = self.mark(c, m);
        c.render(&mut |c| scene(c, &new, !m.warning.is_empty()), hooks);
    }

    /// As update, giving each piece to `to` instead of the screen: the tests' way to see it.
    #[cfg(not(target_arch = "pi32v2"))]
    pub fn pieces<const H: usize>(&mut self, c: &mut Canvas<H>, m: &Model, to: &mut dyn FnMut(kit::canvas::Piece<'_>)) {
        let new = self.mark(c, m);
        while let Some(p) = c.piece(&mut |c| scene(c, &new, !m.warning.is_empty())) {
            to(p);
        }
    }
}
