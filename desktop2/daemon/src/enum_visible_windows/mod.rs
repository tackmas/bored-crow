
cfg_select! {
    windows => {
        mod windows;

        pub use windows::{enum_visible_windows, WindowHandle};
    }
}


use std::borrow::{Borrow};
use std::path::{PathBuf};

use serde::{Deserialize, Serialize};

use crate::browser::{BrowserExe};

#[derive(Debug, Deserialize, Clone, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Exe(PathBuf);

impl Exe {
    pub fn into_inner(self) -> PathBuf {
        self.0
    }
}

impl AsRef<PathBuf> for Exe {
    fn as_ref(&self) -> &PathBuf {
        &self.0
    }
}

impl Borrow<PathBuf> for Exe {
    fn borrow(&self) -> &PathBuf {
        &self.0
    }
}

impl From<BrowserExe> for Exe {
    fn from(browser_exe: BrowserExe) -> Self {
        Self(browser_exe.into_inner())
    }
}