
pub mod macros;
mod qsu;
pub mod saved;
pub mod shared;

use std::cmp::{Ordering as CmpOrdering};

pub use self::qsu::run_daemon;
pub use self::qsu::run::group::block_config::killer::*;
pub use self::qsu::run::group::block_config::time_range::weekday_set_serde;
pub use self::qsu::run::ipc::*;
pub use self::saved::*;
pub use self::shared::*;

pub const APP_NAME: &str = "Curious Crow";

pub fn ordering_by_alphabetical(a: &str, b: &str) -> CmpOrdering {
    let (mut a_bytes, mut b_bytes) = (a.bytes(), b.bytes());
    loop {
        match (a_bytes.next(), b_bytes.next()) {
            (Some(a_byte), Some(b_byte)) => {
                let case_insensitive_ordering = a_byte.to_ascii_lowercase()
                    .cmp(&b_byte.to_ascii_lowercase());

                if case_insensitive_ordering != CmpOrdering::Equal {
                    return case_insensitive_ordering;
                } 

                let case_sensitive_ordering = b_byte.cmp(&a_byte);

                if case_sensitive_ordering != CmpOrdering::Equal {
                    return case_sensitive_ordering;
                }
            },
            (Some(_), None) => return CmpOrdering::Greater,
            (None, Some(_)) => return CmpOrdering::Less,
            (None, None) => return CmpOrdering::Equal
        } 
    }
}