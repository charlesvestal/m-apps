// SPDX-License-Identifier: MIT
//! kit::mem::copy on a computer: the same bytes as copy_from_slice, for every alignment of the source and the
//! destination and lengths up to 200, with the bytes around the destination left as they were.
use kit::mem::copy;

fn main() {
    let src: Vec<u8> = (0..300u32).map(|i| (i * 7 + 3) as u8).collect();
    for from in 0..8 {
        for to in 0..8 {
            for n in 0..200 {
                let mut got = vec![0xEE; 300];
                let mut want = got.clone();
                copy(&mut got[to + 4..to + 4 + n], &src[from + 4..from + 4 + n]);
                want[to + 4..to + 4 + n].copy_from_slice(&src[from + 4..from + 4 + n]);
                if got != want {
                    println!("differs: source at {from}, destination at {to}, {n} bytes");
                    return;
                }
            }
        }
    }
    println!("OK");
}
