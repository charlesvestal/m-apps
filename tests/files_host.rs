// SPDX-License-Identifier: MIT
//! kit/files.rs on this computer, on a card image made by mkfs.fat. See tests/files_test.py.
//!
//!   files_host random IMAGE SEED STEPS OUT   random changes, each checked against a model in memory, with fsck.fat as
//!                                            it goes. OUT gets the files there should be, for mtools to compare.
//!   files_host cuts IMAGE                    the power going at each write of each kind of change
//!   files_host names IMAGE                   short names, folders in pieces, what's refused
use kit::fat::files::{Fail, Files};
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::Mutex;

type Write = (u32, [u8; 512]);
static LOG: Mutex<Option<Vec<Write>>> = Mutex::new(None);
static IMAGE: Mutex<(usize, usize)> = Mutex::new((0, 0));

/// The image, which the card's functions change.
fn image() -> &'static mut [u8] {
    let (at, n) = *IMAGE.lock().unwrap();
    // Safety: leaked by attach(), and this program has one thread.
    unsafe { std::slice::from_raw_parts_mut(at as *mut u8, n) }
}

fn attach(bytes: Vec<u8>) {
    let b: &'static mut [u8] = bytes.leak();
    *IMAGE.lock().unwrap() = (b.as_mut_ptr() as usize, b.len());
    kit::card::attach(b);
}

fn sectors() -> u32 {
    (image().len() / 512) as u32
}

fn mounted() -> Box<Files> {
    let mut f = Box::new(Files::new());
    f.mount(sectors()).unwrap();
    f
}

/// What fsck.fat says is wrong, without what `allowed` names.
fn fsck(work: &str, allowed: &[&str]) -> Vec<String> {
    std::fs::write(work, &*image()).unwrap();
    let out = Command::new("fsck.fat").args(["-n", work]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty() && !l.contains("Leaving filesystem unchanged") && !l.contains(" files, "))
        .filter(|l| !allowed.iter().any(|a| l.contains(a)))
        .map(String::from)
        .collect()
}

struct Random(u64);
impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    fn below(&mut self, n: usize) -> usize {
        self.next() as usize % n
    }
}

/// A byte that isn't known: in a file grown past its end, whatever the card had.
const ANY: u16 = 256;

#[derive(Clone)]
enum Node {
    Folder,
    File(Vec<u16>),
}

/// What the card should have: each path in upper case, its name as given, and what it is.
type Model = BTreeMap<String, (String, Node)>;

fn key(path: &str) -> String {
    path.to_uppercase()
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.into() } else { format!("{folder}/{name}") }
}

fn name(r: &mut Random) -> String {
    let n = r.below(1000);
    match r.below(12) {
        0 => format!("F{n:03}.BIN"),
        1 => format!("f{n:03}.bin"),
        2 => format!("Up{n:03}.Low"),
        3 | 4 => format!("Kick hard {n:03} (take 2).wav"),
        5 => format!("snare+rim,{n:03}=[x];.aiff"),
        6 => format!("žalias ąžuolas {n:03}.wav"),
        7 => format!("日本語の歌 {n:03} 🎵.mp3"),
        8 => format!(".hidden{n:03}"),
        9 => format!("no extension {n:03}"),
        10 => format!("a.b.c.{n:03}.tar.gz"),
        _ => {
            let long = 1 + r.below(90);
            format!("{}{n:03}.x", "long Name ".repeat(1 + long / 10))
        }
    }
}

fn pick(r: &mut Random, m: &Model, folder: Option<bool>) -> Option<String> {
    let of: Vec<&String> =
        m.iter().filter(|(_, v)| folder.is_none_or(|f| f == matches!(v.1, Node::Folder))).map(|(k, _)| k).collect();
    (!of.is_empty()).then(|| of[r.below(of.len())].clone())
}

fn some_folder(r: &mut Random, m: &Model) -> String {
    if r.below(3) == 0 { String::new() } else { pick(r, m, Some(true)).unwrap_or_default() }
}

/// Moves everything under one path to another.
fn move_under(m: &mut Model, from: &str, to: &str) {
    let under = format!("{from}/");
    let inside: Vec<String> = m.keys().filter(|k| k.starts_with(&under)).cloned().collect();
    for k in inside {
        let v = m.remove(&k).unwrap();
        m.insert(format!("{to}/{}", &k[under.len()..]), v);
    }
}

fn read_all(f: &mut Files, path: &str) -> Vec<u8> {
    let mut out = vec![0u8; f.info(path).unwrap().size as usize];
    let n = f.read(path, 0, &mut out).unwrap();
    assert_eq!(n, out.len(), "{path}");
    out
}

fn matches_model(got: &[u8], want: &[u16]) -> bool {
    got.len() == want.len() && got.iter().zip(want).all(|(&g, &w)| w == ANY || u16::from(g) == w)
}

fn listing(f: &mut Files, path: &str) -> Vec<(String, bool, u32)> {
    let mut all = Vec::new();
    let mut name = [0u8; 800];
    while let Some((n, info)) = f.list(path, all.len() as u32, &mut name).unwrap() {
        all.push((String::from_utf8(name[..n].to_vec()).unwrap(), info.folder, info.size));
    }
    all
}

fn check_all(f: &mut Files, m: &Model) {
    let mut folders = vec![String::new()];
    folders.extend(m.iter().filter(|(_, v)| matches!(v.1, Node::Folder)).map(|(k, _)| k.clone()));
    for folder in folders {
        let mut got: Vec<_> = listing(f, &folder).into_iter().collect();
        got.sort();
        let mut want: Vec<_> = m
            .iter()
            .filter(|(k, _)| split(k).0 == folder)
            .map(|(_, (n, node))| match node {
                Node::Folder => (n.clone(), true, 0),
                Node::File(d) => (n.clone(), false, d.len() as u32),
            })
            .collect();
        want.sort();
        assert_eq!(got, want, "in {folder:?}");
    }
    for (path, (_, node)) in m {
        if let Node::File(data) = node {
            assert!(matches_model(&read_all(f, path), data), "{path} differs");
        }
    }
}

fn random(path: &str, seed: u64, steps: usize, out: &str) {
    attach(std::fs::read(path).unwrap());
    let work = format!("{path}.work");
    let mut r = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut m = Model::new();
    let mut f = mounted();
    let (_, free_at_first) = f.space().unwrap();
    for step in 0..steps {
        match r.below(20) {
            0..=3 => {
                let folder = some_folder(&mut r, &m);
                // Mostly files, and a few folders, not too deep.
                let is_folder = r.below(5) == 0 && folder.matches('/').count() < 3;
                let n = name(&mut r);
                let p = join(&folder, &n);
                let want = if m.contains_key(&key(&p)) { Err(Fail::Exists) } else { Ok(()) };
                if p.len().max(key(&p).len()) > 256 {
                    continue;
                }
                assert_eq!(f.create(&p, is_folder), want, "create {p}");
                if want.is_ok() {
                    m.insert(key(&p), (n, if is_folder { Node::Folder } else { Node::File(Vec::new()) }));
                }
            }
            4..=9 => {
                let Some(p) = pick(&mut r, &m, Some(false)) else { continue };
                let Node::File(data) = &mut m.get_mut(&p).unwrap().1 else { unreachable!() };
                // Going on from its end, anywhere in it, or past its end.
                let at = match r.below(5) {
                    0..=2 => data.len(),
                    3 => r.below(data.len() + 1),
                    _ => data.len() + r.below(3000),
                };
                let n = [1, 511, 512, 513, 4096, 16384][r.below(6)];
                let skew = r.below(4);
                let new: Vec<u8> = (0..n + skew).map(|_| r.next() as u8).collect();
                assert_eq!(f.write(&p, at as u32, &new[skew..]), Ok(()), "write {p}");
                if data.len() < at + n {
                    data.resize(at + n, ANY);
                }
                for (to, &b) in data[at..].iter_mut().zip(&new[skew..]) {
                    *to = u16::from(b);
                }
            }
            10 => {
                let Some(p) = pick(&mut r, &m, Some(false)) else { continue };
                let Node::File(data) = &mut m.get_mut(&p).unwrap().1 else { unreachable!() };
                let n = if r.below(4) == 0 { 0 } else { r.below(data.len() + 2000) };
                assert_eq!(f.truncate(&p, n as u32), Ok(()), "truncate {p}");
                data.resize(n, ANY);
            }
            11 | 12 => {
                let Some(p) = pick(&mut r, &m, None) else { continue };
                let full = m.keys().any(|k| k.starts_with(&format!("{p}/")));
                assert_eq!(f.remove(&p), if full { Err(Fail::NotEmpty) } else { Ok(()) }, "remove {p}");
                if !full {
                    m.remove(&p);
                }
            }
            13..=15 => {
                let Some(from) = pick(&mut r, &m, None) else { continue };
                let (folder, _) = split(&from);
                let n = if r.below(4) == 0 { m[&from].0.to_lowercase() } else { name(&mut r) };
                let folder = if r.below(2) == 0 { folder.to_string() } else { some_folder(&mut r, &m) };
                let to = join(&folder, &n);
                let into_itself = format!("{}/", key(&to)).starts_with(&format!("{from}/")) && key(&to) != from;
                let want = if into_itself {
                    Err(Fail::Denied)
                } else if key(&to) != from && m.contains_key(&key(&to)) {
                    Err(Fail::Exists)
                } else {
                    Ok(())
                };
                // (Everything moved with it has to keep a path short enough.)
                let under = m.keys().filter(|k| k.starts_with(&format!("{from}/"))).map(|k| k.len() - from.len()).max();
                if to.len().max(key(&to).len()) + under.unwrap_or(0) > 256 || (into_itself && !matches!(m[&from].1, Node::Folder)) {
                    continue;
                }
                assert_eq!(f.rename(&from, &to), want, "rename {from} to {to}");
                if want.is_ok() {
                    let (_, node) = m.remove(&from).unwrap();
                    move_under(&mut m, &from, &key(&to));
                    m.insert(key(&to), (n, node));
                }
            }
            16 | 17 => {
                let Some(p) = pick(&mut r, &m, Some(false)) else { continue };
                let Node::File(data) = &m[&p].1 else { unreachable!() };
                let at = r.below(data.len() + 100);
                let mut to = vec![0u8; r.below(6000)];
                let n = f.read(&p, at as u32, &mut to).unwrap();
                assert_eq!(n, to.len().min(data.len().saturating_sub(at)), "read {p}");
                assert!(n == 0 || matches_model(&to[..n], &data[at..at + n]), "read {p} at {at}");
            }
            18 => f.flush().unwrap(),
            _ => {
                f.flush().unwrap();
                f = mounted();
            }
        }
        if step % 100 == 99 {
            f.flush().unwrap();
            let wrong = fsck(&work, &[]);
            assert!(wrong.is_empty(), "seed {seed} step {step}: {wrong:?}");
            check_all(&mut f, &m);
            check_all(&mut mounted(), &m);
        }
    }
    f.flush().unwrap();
    std::fs::write(path, &*image()).unwrap();
    // What there should be, in files, for mtools to compare.
    for (p, (_, node)) in &m {
        // Each name on the way as it was given.
        let mut at = String::new();
        let mut shown = String::new();
        for part in p.split('/') {
            at = join(&at, part);
            shown = join(&shown, &m[&at].0);
        }
        let to = format!("{out}/{shown}");
        match node {
            Node::Folder => std::fs::create_dir_all(&to).unwrap(),
            Node::File(d) => {
                std::fs::create_dir_all(split(&to).0).unwrap();
                let had = read_all(&mut f, p);
                let d: Vec<u8> = d.iter().zip(&had).map(|(&w, &h)| if w == ANY { h } else { w as u8 }).collect();
                std::fs::write(&to, d).unwrap();
            }
        }
    }
    // All of it removed: all the room is back, but for what the root grew.
    while let Some(p) = m.keys().next_back().cloned() {
        f.remove(&p).unwrap();
        m.remove(&p);
    }
    f.flush().unwrap();
    assert!(fsck(&work, &[]).is_empty());
    let (_, free) = f.space().unwrap();
    assert!(free <= free_at_first && free + 64 >= free_at_first, "{free_at_first} KB free, then {free}");
    std::fs::remove_file(&work).unwrap();
    println!("  seed {seed}: {steps} changes");
}

/// Runs `change` on `base`, then again with the power going before each of its writes: `check` is told whether it's
/// all there (the last time).
fn every_cut(work: &str, label: &str, base: &[u8], allowed: &[&str], change: &dyn Fn(&mut Files), check: &dyn Fn(&mut Files, bool)) {
    image().copy_from_slice(base);
    let mut f = mounted();
    let before = image().to_vec();
    *LOG.lock().unwrap() = Some(Vec::new());
    kit::card::write_log(Some(|n, data| {
        if let Some(l) = LOG.lock().unwrap().as_mut() {
            l.push((n, *data));
        }
    }));
    change(&mut f);
    f.flush().unwrap();
    kit::card::write_log(None);
    let log = LOG.lock().unwrap().take().unwrap();
    assert!(!log.is_empty(), "{label}: no writes");
    assert_eq!(fsck(work, &[]), Vec::<String>::new(), "{label}: after it");
    let lost = ["Reclaimed", "unused clusters", "Free cluster summary", "Auto-correcting", "FATs differ", "Using first FAT",
        "Orphaned long file name", "Auto-deleting", "Automatically deleting"];
    image().copy_from_slice(&before);
    for cut in 0..=log.len() {
        if cut != 0 {
            let (n, data) = &log[cut - 1];
            image()[*n as usize * 512..][..512].copy_from_slice(data);
        }
        let all: Vec<&str> = lost.iter().chain(allowed).copied().collect();
        let wrong = fsck(work, &all);
        assert!(wrong.is_empty(), "{label}: cut after {cut} of {} writes: {wrong:?}", log.len());
        check(&mut mounted(), cut == log.len());
    }
    println!("  {label}: {} cuts", log.len());
}

fn bytes(n: usize, seed: u64) -> Vec<u8> {
    let mut r = Random(seed * 2 + 1);
    (0..n).map(|_| r.next() as u8).collect()
}

fn cuts(path: &str) {
    attach(std::fs::read(path).unwrap());
    let work = format!("{path}.work");
    let long = "A long name, to be found whole or not at all (take 2).wav";
    let (old, new, keep) = (bytes(6000, 1), bytes(9000, 2), bytes(5000, 3));
    // How full the folder is decides which sectors an entry goes in.
    for filler in [0, 3, 9, 11, 13, 14] {
        image().copy_from_slice(&std::fs::read(path).unwrap());
        let mut f = mounted();
        for p in ["S", "T"] {
            f.create(p, true).unwrap();
        }
        for i in 0..filler {
            f.create(&format!("S/F{i:02}"), false).unwrap();
            f.write(&format!("S/F{i:02}"), 0, &keep[..700]).unwrap();
        }
        f.create("S/old.wav", false).unwrap();
        f.write("S/old.wav", 0, &old).unwrap();
        f.create("KEEP.TXT", false).unwrap();
        f.write("KEEP.TXT", 0, &keep).unwrap();
        f.create("T/inner", true).unwrap();
        f.create("T/inner/deep.wav", false).unwrap();
        f.write("T/inner/deep.wav", 0, &old).unwrap();
        f.flush().unwrap();
        let base = image().to_vec();
        let others = |f: &mut Files| {
            assert!(read_all(f, "KEEP.TXT") == keep);
            for i in 0..filler {
                assert!(read_all(f, &format!("S/F{i:02}")) == keep[..700]);
            }
        };
        let run = |label: &str, allowed: &[&str], change: &dyn Fn(&mut Files), check: &dyn Fn(&mut Files, bool)| {
            every_cut(&work, &format!("{label} after {filler}"), &base, allowed, change, &|f, whole| {
                others(f);
                check(f, whole);
            });
        };
        run("a new file", &[], &|f| f.create(&join("S", long), false).unwrap(), &|f, whole| {
            let n = listing(f, "S").iter().filter(|e| e.0 == long).count();
            assert_eq!(listing(f, "S").len(), filler + 1 + n, "{:?}", listing(f, "S"));
            assert!(n == 1 || !whole);
        });
        run("a new folder", &[], &|f| f.create(&join("S", long), true).unwrap(), &|f, whole| {
            let there = listing(f, "S").iter().any(|e| e.0 == long && e.1);
            assert!(there || !whole);
            assert!(!there || listing(f, &join("S", long)).is_empty());
        });
        // While a file grows, what it had is there. fsck can find clusters past the size it says.
        let growing = ["File size is", "Truncating file", "/S/OLD.WAV", "/S/old.wav"];
        run("a file growing", &growing, &|f| f.write("S/old.wav", old.len() as u32, &new).unwrap(), &|f, whole| {
            let got = read_all(f, "S/old.wav");
            assert!(got[..old.len()] == old && (got.len() == old.len() || got[old.len()..] == new));
            assert!(got.len() == old.len() + new.len() || !whole);
        });
        run("a file cut", &growing, &|f| f.truncate("S/old.wav", 1500).unwrap(), &|f, whole| {
            let got = read_all(f, "S/old.wav");
            assert!(got == old[..1500] || (got == old && !whole));
        });
        run("a file emptied", &growing, &|f| f.truncate("S/old.wav", 0).unwrap(), &|f, whole| {
            let got = read_all(f, "S/old.wav");
            assert!(got.is_empty() || (got == old && !whole));
        });
        run("a file removed", &[], &|f| f.remove("S/old.wav").unwrap(), &|f, whole| match f.info("S/old.wav") {
            Err(e) => assert_eq!(e, Fail::NotFound),
            Ok(_) => assert!(read_all(f, "S/old.wav") == old && !whole),
        });
        // Renamed, it's there under one name or the other, or both.
        let both = ["share clusters", "File size is", "Truncating file", "Truncating second", "Truncating to", "/S/", "/T/", "and"];
        for to in [join("S", long), "S/OLD.wav".into(), "S/new.wav".into(), join("T", long)] {
            run(&format!("renamed {to}"), &both, &|f| f.rename("S/old.wav", &to).unwrap(), &|f, whole| {
                let got = f.info(&to).is_ok();
                let had = f.info("S/old.wav").is_ok();
                assert!(got || had);
                assert!(got || !whole);
                for p in [(got, to.as_str()), (had, "S/old.wav")] {
                    assert!(!p.0 || read_all(f, p.1) == old);
                }
            });
        }
        let moving = ["share clusters", "File size is", "Truncating file", "Truncating second", "Truncating to", "/S/", "/T/", "and", "..", "Start does point", "Expected a valid",
            "Start (", "Fixing"];
        run("a folder moved", &moving, &|f| f.rename("T/inner", &join("S", long)).unwrap(), &|f, _| {
            let to = join("S", long);
            let at = if f.info(&to).is_ok() { to } else { "T/inner".into() };
            assert!(read_all(f, &join(&at, "deep.wav")) == old);
        });
    }
    std::fs::remove_file(&work).unwrap();
}

fn names(path: &str) {
    attach(std::fs::read(path).unwrap());
    let work = format!("{path}.work");
    let mut f = mounted();
    f.create("N", true).unwrap();
    // Many names with one beginning: each gets a short name of its own.
    for i in 0..300 {
        f.create(&format!("N/Kick hard number {i:03}.wav"), false).unwrap();
    }
    f.flush().unwrap();
    assert_eq!(fsck(&work, &[]), Vec::<String>::new());
    let all = listing(&mut f, "N");
    assert_eq!(all.len(), 300);
    assert!(all.iter().enumerate().all(|(i, e)| e.0 == format!("Kick hard number {i:03}.wav")));
    // Its short name finds it too, so nothing else can have it.
    assert!(f.info("N/KICKHA~1.WAV").is_ok());
    assert_eq!(f.create("N/kickha~1.wav", false), Err(Fail::Exists));
    // Holes of every size, filled again.
    for i in (0..300).filter(|i| i % 7 < 3) {
        f.remove(&format!("N/Kick hard number {i:03}.wav")).unwrap();
    }
    for i in 0..60 {
        f.create(&format!("N/{}", "x".repeat(1 + i * 4)), false).unwrap();
    }
    f.flush().unwrap();
    assert_eq!(fsck(&work, &[]), Vec::<String>::new());
    // The longest name, and one longer.
    let most = "ž".repeat(120);
    f.create(&most, false).unwrap();
    assert!(listing(&mut f, "").iter().any(|e| e.0 == most));
    assert_eq!(f.create(&"y".repeat(256), false), Err(Fail::BadName));
    f.create(&"y".repeat(255), true).unwrap();
    // Names match whatever their case, past ASCII too.
    for (a, b) in [("ąčęž.txt", "ĄČĘŽ.TXT"), ("привет", "ПРИВЕТ"), ("Ωmega", "ωMEGA"), ("ÿ.x", "Ÿ.x")] {
        f.create(a, false).unwrap();
        assert!(f.info(b).is_ok(), "{b}");
        assert_eq!(f.create(b, false), Err(Fail::Exists), "{b}");
    }
    // What FAT refuses, and what's left off a name's end.
    for bad in ["a:b", "what?", "a*b", "\"q\"", "<", ">", "|", "back\\slash", "tab\t", "...", " ", "N/..", ".", "bad:/x"] {
        assert_eq!(f.create(bad, false), Err(Fail::BadName), "{bad:?}");
    }
    f.create("dots at the end...", false).unwrap();
    assert!(f.info("dots at the end").is_ok());
    assert_eq!(f.info("nothing").err(), Some(Fail::NotFound));
    assert_eq!(f.info("nothing/x").err(), Some(Fail::NoPath));
    assert_eq!(f.info("Ωmega/x").err(), Some(Fail::NoPath));
    assert_eq!(f.list("Ωmega", 0, &mut [0; 20]).err(), Some(Fail::NoPath));
    assert_eq!(f.read("N", 0, &mut [0; 4]).err(), Some(Fail::NotFound));
    assert_eq!(f.rename("N", "N/inside"), Err(Fail::Denied));
    assert_eq!(f.remove("N"), Err(Fail::NotEmpty));
    // A name with no room for it: no length, and the next one still comes.
    let mut small = [0u8; 8];
    let lengths: Vec<usize> = (0..).map_while(|i| f.list("N", i, &mut small).unwrap()).map(|e| e.0).collect();
    assert!(lengths.len() > 200 && lengths.contains(&0) && lengths.contains(&5), "{lengths:?}");
    f.flush().unwrap();
    assert_eq!(fsck(&work, &[]), Vec::<String>::new());
    // A full card: nothing changes, and the room comes back.
    let (_, free) = f.space().unwrap();
    f.create("big", false).unwrap();
    let chunk = bytes(16384, 9);
    let mut at = 0;
    while f.write("big", at, &chunk).is_ok() {
        at += chunk.len() as u32;
    }
    assert_eq!(f.info("big").unwrap().size, at);
    assert_eq!(f.write("big", at, &chunk), Err(Fail::Full));
    assert_eq!(f.truncate("big", at + (1 << 20)), Err(Fail::Full));
    while f.create(&format!("folder {at}"), true).is_ok() {
        at += 1;
    }
    f.flush().unwrap();
    assert_eq!(fsck(&work, &[]), Vec::<String>::new());
    f.remove("big").unwrap();
    assert!(f.space().unwrap().1 > free - 64);
    // The count a card doesn't have is made.
    f.flush().unwrap();
    let counted = f.space().unwrap();
    image()[512 + 488..512 + 492].fill(0xff);
    assert_eq!(mounted().space().unwrap(), counted);
    std::fs::remove_file(&work).unwrap();
    println!("  names OK");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let a = |i: usize| args.get(i).map_or("", String::as_str);
    match a(1) {
        "random" => random(a(2), a(3).parse().unwrap(), a(4).parse().unwrap(), a(5)),
        "cuts" => cuts(a(2)),
        "names" => names(a(2)),
        _ => std::process::exit(2),
    }
}
