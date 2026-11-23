//! [![github]](https://github.com/dtolnay/itoa)&ensp;[![crates-io]](https://crates.io/crates/itoa)&ensp;[![docs-rs]](https://docs.rs/itoa)
//!
//! [github]: https://img.shields.io/badge/github-8da0cb?style=for-the-badge&labelColor=555555&logo=github
//! [crates-io]: https://img.shields.io/badge/crates.io-fc8d62?style=for-the-badge&labelColor=555555&logo=rust
//! [docs-rs]: https://img.shields.io/badge/docs.rs-66c2a5?style=for-the-badge&labelColor=555555&logo=docs.rs
//!
//! <br>
//!
//! This crate provides a fast conversion of integer primitives to decimal
//! strings. The implementation comes straight from [libcore] but avoids the
//! performance penalty of going through [`core::fmt::Formatter`].
//!
//! See also [`zmij`] for printing floating point primitives.
//!
//! [libcore]: https://github.com/rust-lang/rust/blob/1.92.0/library/core/src/fmt/num.rs#L190-L253
//! [`zmij`]: https://github.com/dtolnay/zmij
//!
//! # Example
//!
//! ```
//! fn main() {
//!     let mut buffer = itoa::Buffer::new();
//!     let printed = buffer.format(128u64);
//!     assert_eq!(printed, "128");
//! }
//! ```
//!
//! # Performance
//!
//! The [itoa-benchmark] compares this library and other Rust integer formatting
//! implementations across a range of integer sizes. The vertical axis in this
//! chart shows nanoseconds taken by a single execution of
//! `itoa::Buffer::new().format(value)` so a lower result indicates a faster
//! library.
//!
//! [itoa-benchmark]: https://github.com/dtolnay/itoa-benchmark
//!
//! ![performance](https://raw.githubusercontent.com/dtolnay/itoa/master/itoa-benchmark.png)


#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::expl_impl_clone_on_copy,
    clippy::identity_op,
    clippy::items_after_statements,
    clippy::must_use_candidate,
    clippy::needless_doctest_main,
    clippy::unreadable_literal
)]


use core::mem::{self, MaybeUninit};
use core::str;

const U64_MAX_STR_LEN: usize = u64::MAX.ilog10() as usize + 1;
const BYTES_LEN: usize = U64_MAX_STR_LEN * 2 + 1;

pub struct Buffer([MaybeUninit<u8>; BYTES_LEN]);

impl Buffer {
    pub fn new() -> Self {
        Self([MaybeUninit::uninit(); BYTES_LEN])
    }
    pub fn format(&mut self, first: u64, second: u64) -> &str {
        // SAFETY: BYTES_LEN > U64_MAX_STR_LEN
        let second_buffer = unsafe { 
            self.0
                .last_chunk_mut::<U64_MAX_STR_LEN>()
                .unwrap_unchecked()
        };

        let offset_second = fmt(second, second_buffer);

        const HYPHEN_BYTE: u8 = b'-';

        // SAFETY: offset_second <= 19, so the index is <= 39 < BYTES_LEN.
        unsafe {
            self.0
                .get_unchecked_mut(U64_MAX_STR_LEN + offset_second)
                .write(HYPHEN_BYTE);
        }

        // SAFETY: fmt() writes >= 1 digit, so offset_second <= 19 and the
        // slice has length >= BYTES_LEN - 19 = 22 >= U64_MAX_STR_LEN.
        let first_buffer = unsafe {
            self.0[offset_second..]
                .first_chunk_mut::<U64_MAX_STR_LEN>()
                .unwrap_unchecked()
        };
        let offset_first = fmt(first, first_buffer);

        let start = offset_first + offset_second;
        
        // SAFETY: first's window ends at offset_second + U64_MAX_STR_LEN, which is the
        // hyphen's index, and second's digits start right after it, so buf[start..]
        // is contiguous and fully written. start <= 38 < BYTES_LEN, and everything
        // written is ASCII.
        unsafe {
            let tail = self.0.get_unchecked(start..);
            str::from_utf8_unchecked(&*(tail as *const [MaybeUninit<u8>] as *const [u8]))
        }
    }
}


#[repr(C, align(2))]
struct DecimalPairs([u8; 200]);

// The string of all two-digit numbers in range 00..99 is used as a lookup table.
static DECIMAL_PAIRS: DecimalPairs = DecimalPairs(
    *b"0001020304050607080910111213141516171819\
       2021222324252627282930313233343536373839\
       4041424344454647484950515253545556575859\
       6061626364656667686970717273747576777879\
       8081828384858687888990919293949596979899",
);

// Returns {value / 100, value % 100} correct for values of up to 4 digits.
fn divmod100(value: u32) -> (u32, u32) {
    debug_assert!(value < 10_000);
    const EXP: u32 = 19; // 19 is faster or equal to 12 even for 3 digits.
    const SIG: u32 = (1 << EXP) / 100 + 1;
    let div = (value * SIG) >> EXP; // value / 100
    (div, value - div * 100)
}

/// This function converts a slice of ascii characters into a `&str` starting
/// from `offset`.
///
/// # Safety
///
/// `buf` content starting from `offset` index MUST BE initialized and MUST BE
/// ascii characters.
unsafe fn slice_buffer_to_str(buf: &[MaybeUninit<u8>], offset: usize) -> &str {
    // SAFETY: `offset` is always included between 0 and `buf`'s length.
    let written = unsafe { buf.get_unchecked(offset..) };
    // SAFETY: (`assume_init_ref`) All buf content since offset is set.
    // SAFETY: (`from_utf8_unchecked`) Writes use ASCII from the lookup table exclusively.
    unsafe { str::from_utf8_unchecked(&*(written as *const [MaybeUninit<u8>] as *const [u8])) }
}


fn fmt(u: u64, buf: &mut [MaybeUninit<u8>; U64_MAX_STR_LEN]) -> usize {
    // Count the number of bytes in buf that are not initialized.
    let mut offset = buf.len();
    // Consume the least-significant decimals from a working copy.
    let mut remain = u;

    // Format per four digits from the lookup table.
    // Four digits need a 16-bit $Unsigned or wider.
    while mem::size_of::<u64>() > 1
        && remain
            > 999
                .try_into()
                .expect("branch is not hit for types that cannot fit 999 (u8)")
    {
        offset -= 4;

        // pull two pairs
        let scale: u64 = 1_00_00
            .try_into()
            .expect("branch is not hit for types that cannot fit 1E4 (u8)");
        let quad = remain % scale;
        remain /= scale;
        let (pair1, pair2) = divmod100(quad as u32);
        unsafe {
            buf.get_unchecked_mut(offset + 0)
                .write(*DECIMAL_PAIRS.0.get_unchecked(pair1 as usize * 2 + 0));
            buf.get_unchecked_mut(offset + 1)
                .write(*DECIMAL_PAIRS.0.get_unchecked(pair1 as usize * 2 + 1));
            buf.get_unchecked_mut(offset + 2)
                .write(*DECIMAL_PAIRS.0.get_unchecked(pair2 as usize * 2 + 0));
            buf.get_unchecked_mut(offset + 3)
                .write(*DECIMAL_PAIRS.0.get_unchecked(pair2 as usize * 2 + 1));
        }
    }

    // Format per two digits from the lookup table.
    if remain > 9 {
        offset -= 2;

        let (last, pair) = divmod100(remain as u32);
        remain = last as u64;
        unsafe {
            buf.get_unchecked_mut(offset + 0)
                .write(*DECIMAL_PAIRS.0.get_unchecked(pair as usize * 2 + 0));
            buf.get_unchecked_mut(offset + 1)
                .write(*DECIMAL_PAIRS.0.get_unchecked(pair as usize * 2 + 1));
        }
    }

    // Format the last remaining digit, if any.
    if remain != 0 || u == 0 {
        offset -= 1;

        // Either the compiler sees that remain < 10, or it prevents
        // a boundary check up next.
        let last = remain as u8 & 15;
        unsafe { buf.get_unchecked_mut(offset).write(b'0' + last) };
        // not used: remain = 0;
    }

    offset
}


// Encodes the 16 least-significant decimals of n into `buf[OFFSET..OFFSET + 16]`.
fn enc_16lsd<const OFFSET: usize>(buf: &mut [MaybeUninit<u8>], n: u64) {
    // Consume the least-significant decimals from a working copy.
    let mut remain = n;

    // Format per four digits from the lookup table.
    for quad_index in (1..4).rev() {
        // pull two pairs
        let quad = remain % 1_00_00;
        remain /= 1_00_00;
        let (pair1, pair2) = divmod100(quad as u32);
        unsafe {
            buf[quad_index * 4 + OFFSET + 0]
                .write(*DECIMAL_PAIRS.0.get_unchecked(pair1 as usize * 2 + 0));
            buf[quad_index * 4 + OFFSET + 1]
                .write(*DECIMAL_PAIRS.0.get_unchecked(pair1 as usize * 2 + 1));
            buf[quad_index * 4 + OFFSET + 2]
                .write(*DECIMAL_PAIRS.0.get_unchecked(pair2 as usize * 2 + 0));
            buf[quad_index * 4 + OFFSET + 3]
                .write(*DECIMAL_PAIRS.0.get_unchecked(pair2 as usize * 2 + 1));
        }
    }

    // final two pairs
    let (pair1, pair2) = divmod100(remain as u32);
    unsafe {
        buf[OFFSET + 0].write(*DECIMAL_PAIRS.0.get_unchecked(pair1 as usize * 2 + 0));
        buf[OFFSET + 1].write(*DECIMAL_PAIRS.0.get_unchecked(pair1 as usize * 2 + 1));
        buf[OFFSET + 2].write(*DECIMAL_PAIRS.0.get_unchecked(pair2 as usize * 2 + 0));
        buf[OFFSET + 3].write(*DECIMAL_PAIRS.0.get_unchecked(pair2 as usize * 2 + 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concat() {
        let mut b = Buffer::new();
        assert_eq!(b.format(12, 34), "1234");
        assert_eq!(b.format(0, 0), "00");
        assert_eq!(b.format(u64::MAX, u64::MAX), "1844674407370955161518446744073709551615");
        assert_eq!(b.format(1, 23), "123");
    }
}

