use core::{ascii::Char, mem::transmute, time::Duration};
use std::time::SystemTime;

#[inline(always)]
pub const fn hex_digit(x: u8) -> Char {
    match x {
        0..10 => unsafe { Char::from_u8_unchecked(x + 48) },
        10..16 => unsafe { Char::from_u8_unchecked(x + 87) },
        _ => unsafe { core::hint::unreachable_unchecked() },
    }
}

#[inline]
#[allow(clippy::transmute_undefined_repr)]
pub const fn get_millis(time: SystemTime) -> u128 {
    unsafe { transmute::<SystemTime, Duration>(time).as_millis() }
}

#[inline]
#[allow(clippy::transmute_undefined_repr)]
pub const fn from_millis(time: u64) -> SystemTime {
    unsafe { transmute::<Duration, SystemTime>(Duration::from_millis(time)) }
}
