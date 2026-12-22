// SPDX-License-Identifier: MPL-2.0
// Copyright (C) 2026 Leo Kuroshita (@kurogedelic), Hügelton Instruments
// Copyright (C) 2026 Charles Vestal
//! A function called at a steady rate by TIMER5's interrupt, for what can't wait for a card write or a drawing: USB
//! audio has a packet every millisecond, and a card can be busy for a hundred. The timer's and the interrupt
//! controller's registers are felucca-bsp's (chip/fm1_timer.h, chip/fm1_irq.h; MPL-2.0).
//!
//! An app that has started a tick resets rather than returning to what started it (m-bootloader's docs/SPEC.md §11.8).
//! The function runs on the exception stack, so the app's app.mk gives that room: `<name>_EXCEPTION_STACK := 0x1000`.
//! It must not use what the rest of the app does: hal_delay_us()'s timer, the card, the screen.
use crate::Global;
use crate::hw::{Reg, sync_cpu};

const CON: Reg = Reg::at::<0x10900>();
const COUNT: Reg = Reg::at::<0x10904>();
const PERIOD: Reg = Reg::at::<0x10908>();
/// The crystal over 4.
const CLOCK_HZ: u32 = 6_000_000;
const PENDING: u32 = 0x4000;
const RUN: u32 = 0x4019;
#[cfg(target_arch = "pi32v2")]
const IRQ: usize = 63;
#[cfg(target_arch = "pi32v2")]
const VECTORS: usize = 0x01c7_fe00;
#[cfg(target_arch = "pi32v2")]
const ICFG: usize = 0x01ee_f100;
#[cfg(target_arch = "pi32v2")]
const ICFG_WORDS: usize = 32;
/// The CPU exception's bits in the first word: the guard's (kit/app.rs), which stay.
#[cfg(target_arch = "pi32v2")]
const EXCEPTION: u32 = 0xf0;
#[cfg(target_arch = "pi32v2")]
const PRIORITY: u32 = 4;

static HANDLER: Global<Option<fn()>> = Global::new(None);
static ON: Global<bool> = Global::new(false);

#[cfg(target_arch = "pi32v2")]
unsafe extern "C" {
    fn app_tick_entry();
}

/// Called by kit/start.S.
#[unsafe(no_mangle)]
extern "C" fn app_tick() {
    CON.set(PENDING);
    if let Some(f) = HANDLER.read() {
        f();
    }
}

/// Calls `f` `hz` times a second from now on.
pub fn start(hz: u32, f: fn()) {
    HANDLER.set(Some(f));
    CON.write(PENDING);
    COUNT.write(0);
    PERIOD.write(CLOCK_HZ / hz);
    #[cfg(target_arch = "pi32v2")]
    {
        let word = |a: usize| core::ptr::with_exposed_provenance_mut::<u32>(a);
        // Safety: the vector table and the interrupt controller. Nothing the ROM or a bootloader left on may come in
        // once interrupts are: their code is gone.
        unsafe {
            for n in 0..ICFG_WORDS {
                let p = word(ICFG + 4 * n);
                p.write_volatile(if n == 0 { p.read_volatile() & EXCEPTION } else { 0 });
            }
            word(VECTORS + 4 * IRQ).write_volatile(app_tick_entry as *const () as usize as u32);
            word(ICFG + 4 * (IRQ / 8)).write_volatile((PRIORITY << 1 | 1) << (IRQ % 8 * 4));
        }
    }
    CON.write(RUN);
    ON.set(true);
    sync_cpu();
    #[cfg(target_arch = "pi32v2")]
    // Safety: the one interrupt there is has its vector.
    unsafe {
        let mut on: u32;
        core::arch::asm!("{0} = icfg", out(reg) on);
        on |= 0x100;
        core::arch::asm!("icfg = {0}", "csync", "sti", in(reg) on);
    }
}

/// Does something short that the tick mustn't come in the middle of, such as taking what it counted: the CPU has no
/// instruction to swap a word.
pub fn alone<T>(f: impl FnOnce() -> T) -> T {
    crate::hw::irq_off();
    let r = f();
    #[cfg(target_arch = "pi32v2")]
    if ON.read() {
        // Safety: as start() left it.
        unsafe { core::arch::asm!("csync", "sti") }
    }
    r
}

pub fn stop() {
    ON.set(false);
    crate::hw::irq_off();
    CON.write(PENDING);
    sync_cpu();
}
