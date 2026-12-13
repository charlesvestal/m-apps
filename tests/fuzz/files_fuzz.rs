// SPDX-License-Identifier: MIT
//! libFuzzer: kit/files.rs on any card image: the input's last 64 bytes are what's done, the rest the card. However
//! damaged the card, nothing may panic or hang, and no sector past the card is asked for.
#![no_main]
#[macro_use]
#[path = "target.rs"]
mod target;
use kit::card;
use kit::fat::files::Files;

const MOST: usize = 96 * 1024;
const ACTS: usize = 64;
const NAMES: [&str; 8] = [
    "WIFI.TXT",
    "MBOOT/APPS",
    "MBOOT/a long name for a file (take 2).wav",
    "MBOOT",
    "new.txt",
    "MBOOT/APPS/Renamed, and ąčę 🎵",
    "MBOOT/APPS/HELLO/x",
    "A long name in the root.bin",
];

fn within(n: u32) -> bool {
    // Safety: one thread.
    let sectors = unsafe { SECTORS };
    if n >= sectors {
        eprintln!("sector {n} of {sectors}");
        std::process::abort();
    }
    true
}

static mut SECTORS: u32 = 0;

fuzz!(|data| {
    if data.len() > MOST || data.len() < ACTS {
        return;
    }
    let (card_bytes, acts) = data.split_at(data.len() - ACTS);
    let sectors = card_bytes.len().div_ceil(512);
    let image: &'static mut [u8] = Box::leak(vec![0u8; sectors * 512].into_boxed_slice());
    image[..card_bytes.len()].copy_from_slice(card_bytes);
    let image_at: *mut [u8] = image;
    // Safety: one thread.
    unsafe { SECTORS = sectors as u32 };
    card::attach(image);
    if sectors != 0 {
        card::hooks(Some(within), Some(within));
        run(sectors as u32, acts);
    }
    card::attach(&mut []);
    // Safety: leaked above, and the card no longer holds it.
    drop(unsafe { Box::from_raw(image_at) });
});

fn run(sectors: u32, acts: &[u8]) {
    let mut f = Box::new(Files::new());
    if f.mount(sectors).is_err() {
        return;
    }
    let mut buffer = vec![0x5au8; 5000];
    let mut name = [0u8; 260];
    let mut index = 0;
    for a in acts.chunks_exact(4) {
        let path = NAMES[usize::from(a[1] & 7)];
        let other = NAMES[usize::from(a[1] >> 3 & 7)];
        let n = u32::from(a[2]) << (a[3] & 31);
        let skew = usize::from(a[3] >> 5 & 3);
        let some = &mut buffer[skew..skew + 8 + usize::from(a[2]) * 16];
        match a[0] % 12 {
            0 => drop(f.info(path)),
            1 => drop(f.read(path, n, some)),
            2 | 3 => drop(f.write(path, n, some)),
            4 => drop(f.create(path, false)),
            5 => drop(f.create(path, true)),
            6 => drop(f.truncate(path, n)),
            7 => drop(f.remove(path)),
            8 => drop(f.rename(path, other)),
            9 => {
                let _ = f.list(if a[1] & 8 == 0 { "" } else { path }, index, &mut name);
                index = (index + 1) % 40;
            }
            10 => drop(f.space()),
            _ => drop(f.flush()),
        }
    }
    let _ = f.flush();
}
