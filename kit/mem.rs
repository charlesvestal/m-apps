// SPDX-License-Identifier: MIT
//! Copying bytes a word at a time, for the copies that keep time. The runtime's memcpy goes a byte at a time, to stay
//! small; this copied 8 MB through Card Share's TCP rings in 0.36 s rather than 0.89 s.

/// Copies `from` into `to`, which are the same length. Whole words when the two line up the same, and otherwise
/// words made of two the source has, shifted; bytes at the ends.
#[cfg_attr(target_arch = "pi32v2", optimize(speed))]
pub fn copy(to: &mut [u8], from: &[u8]) {
    let n = to.len().min(from.len());
    let (mut d, mut s) = (to.as_mut_ptr(), from.as_ptr());
    let mut left = n;
    // Safety: every access below is within the first n bytes of both, or (the shifted loads) within an aligned word
    // that holds one of the source's bytes, which is memory the source is in.
    unsafe {
        // Bytes until the destination is word-aligned.
        while left > 0 && d as usize & 3 != 0 {
            d.write_volatile(*s);
            (d, s, left) = (d.add(1), s.add(1), left - 1);
        }
        let k = s as usize & 3;
        if k == 0 {
            while left >= 16 {
                let (dw, sw) = (d.cast::<u32>(), s.cast::<u32>());
                dw.write_volatile(*sw);
                dw.add(1).write_volatile(*sw.add(1));
                dw.add(2).write_volatile(*sw.add(2));
                dw.add(3).write_volatile(*sw.add(3));
                (d, s, left) = (d.add(16), s.add(16), left - 16);
            }
            while left >= 4 {
                d.cast::<u32>().write_volatile(*s.cast::<u32>());
                (d, s, left) = (d.add(4), s.add(4), left - 4);
            }
        } else if left >= 8 {
            // Little-endian: a word of the destination is the high bytes of one aligned source word and the low
            // bytes of the next. The last word loaded is the one holding s + 3, which is a source byte.
            let (lo, hi) = (8 * k as u32, 32 - 8 * k as u32);
            let mut a = s.sub(k).cast::<u32>();
            let mut w = a.read_volatile();
            while left >= 4 {
                let next = a.add(1).read_volatile();
                d.cast::<u32>().write_volatile(w >> lo | next << hi);
                (w, a, d, s, left) = (next, a.add(1), d.add(4), s.add(4), left - 4);
            }
        }
        while left > 0 {
            d.write_volatile(*s);
            (d, s, left) = (d.add(1), s.add(1), left - 1);
        }
    }
}
