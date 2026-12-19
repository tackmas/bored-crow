cfg_select! {
    windows => {
        mod windows;

        pub use windows::{BrowserError, BrowserExe, Browsers, InstalledBrowserExes, B};
    }
}

use std::ffi::{OsString};
use std::path::{PathBuf};

fn unquote(os_string: OsString) -> PathBuf {
    let mut encoded_bytes = os_string
        .into_encoded_bytes();

    let Some(start) = encoded_bytes
        .iter()
        .position(|&b| b != b'"') 
    else {
        return PathBuf::new();
    };

    let end = encoded_bytes
        .iter()
        .rposition(|&b| b != b'"')
        .expect("`start` exists, so there must be a non-quote char");

    encoded_bytes.truncate(end + 1);
    encoded_bytes.drain(..start);

    // SAFETY: the slice comes from `into_encoded_bytes` and is only trimmed
    // at ASCII `"` boundaries, which is a valid split point.
    unsafe {
        OsString::from_encoded_bytes_unchecked(encoded_bytes)
    }
    .into()
}  
