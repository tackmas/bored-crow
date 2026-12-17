
mod browser_key;
mod start_menu_internet_key;

use std::array::{IntoIter};
use std::ffi::{OsString};
use std::io::{self, ErrorKind, Result as IoResult};
use std::path::{Path, PathBuf};
use std::sync::{Arc};

use const_format::{concatcp};

use tracing::{debug, error, instrument, warn};

use utils::anyhow_ext::{self, ContextExt};

use winreg::{HKCU, HKLM, RegKey};

use self::browser_key::{BrowserKey};
use self::start_menu_internet_key::{StartMenuInternetKey};

use super::unquote;

const RELEVANT_HIVES: [(&RegKey, &str); 2] = [(HKLM, "HKLM"), (HKCU, "HKCU")];

const START_MENU_INTERNET_KEY_PATHS: [(&RegKey, &str, &str); 3] = {
    let [(hklm, hklm_name), (hkcu, hkcu_name)] = RELEVANT_HIVES;

    [
        (hklm, hklm_name, START_MENU_INTERNET_KEY),
        (hklm, hklm_name, START_MENU_INTERNET_32_KEY),
        (hkcu, hkcu_name, START_MENU_INTERNET_KEY),
    ]
};

const START_MENU_INTERNET_KEY: &str = r"Software\Clients\StartMenuInternet";
const START_MENU_INTERNET_32_KEY: &str = r"Software\Wow6432Node\Clients\StartMenuInternet";

#[derive(Debug)]
pub struct InstalledBrowserExes {
    brave: anyhow_ext::Result<Option<Exe>>,
    chrome: anyhow_ext::Result<Option<Exe>>,
    edge: anyhow_ext::Result<Option<Exe>>,
    firefox: anyhow_ext::Result<Option<Exe>>,
    opera_gx: anyhow_ext::Result<Option<Exe>> 
}

impl InstalledBrowserExes {
    pub fn get() -> Self {
        let start_menu_internet_keys = StartMenuInternetKey::all().unwrap();
        let find = |browser_name: &str| -> Result<Option<_>, _> {
            let b = start_menu_internet_keys
                .as_ref()
                .try_map(|start_menu_internet_key| start_menu_internet_key.get_browser_exe(browser_name))?;

            Ok(Exe::from_b(b))
        };

        Self {
            brave: find("Brave"),
            chrome: find("Chrome"),
            edge: find("Edge"),
            firefox: find("Firefox"),
            opera_gx: find("Opera GX"),
        }         
    }
}

impl<'a> IntoIterator for &'a mut InstalledBrowserExes {
    type Item = &'a mut B<Option<PathBuf>>;
    type IntoIter = IntoIter<Self::Item, 5>;

    fn into_iter(self) -> Self::IntoIter {
        let InstalledBrowserExes { brave, chrome, edge, firefox, opera_gx } = self;

        [brave, chrome, edge, firefox, opera_gx].into_iter()
    }
}

#[derive(Debug, Clone)]
pub enum Exe {
    One(PathBuf),
    Multiple(B<Option<PathBuf>>)
}


impl Exe {
    fn from_b(b: B<Option<PathBuf>>) -> Option<Self> {
        let b_refs = b.as_array();
        let mut b_iter = b_refs.iter().copied().flatten();
        let first = b_iter.next()?;

        if b_iter.all(|exe| exe == first) {
            let browser_exe = b.into_iter().flatten().next().map(Self::One);
            debug_assert!(browser_exe.is_some(), "`b_iter.next()` above returns early if None");
            browser_exe
        } else {
            Some(Self::Multiple(b))
        }
    }
}


#[derive(Clone, Debug)]
pub struct B<T> {
    user: T,
    system: T,
    system32: T
}

impl<T> B<T> {
    fn as_array(&self) -> [&T; 3] {
        let Self { user, system, system32 } = self;
    
        [user, system, system32]
    }
    fn into_array(self) -> [T; 3] {
        let Self { user, system, system32 } = self;
    
        [user, system, system32]
    }
    fn as_ref(&self) -> B<&T> {
        let Self { user, system, system32 } = self;
        B { user, system, system32 }        
    }
    fn map<U>(self, f: impl FnMut(T) -> U) -> B<U> {
        let Self { user, system, system32 } = self;
        let [user, system, system32] = [user, system, system32].map(f);
        B { user, system, system32 }
    }

    fn try_map<U, E>(self, mut f: impl FnMut(T) -> Result<U, E>) -> Result<B<U>, E> {
        Ok(B {
            user: f(self.user)?,
            system: f(self.system)?,
            system32: f(self.system32)?,
        })
    }
}

impl<T> B<Option<T>> {
    fn none() -> Self {
        Self {
            user: None,
            system: None,
            system32: None
        }
    }
}

impl B<RegKey> {
    fn start_menu_internet_keys() -> io::Result<Self> {
        let [a, b, c] = START_MENU_INTERNET_KEY_PATHS
            .map(|(hive, hive_name, key_path)| {
                hive
                    .open_subkey(key_path)
                    .inspect_err(|err| error!(?err, "Error opening {key_path} of {hive_name}"))
            });

        Ok(Self {
            user: c?,
            system: a?,
            system32: b?
        })
    }
}


impl<T> IntoIterator for B<T> {
    type Item = T;
    type IntoIter = IntoIter<T, 3>;

    fn into_iter(self) -> Self::IntoIter {
        let Self { user, system, system32} = self;

        [user, system, system32].into_iter()
    }
} 

impl<'a, T> IntoIterator for &'a B<T> {
    type Item = &'a T;
    type IntoIter = IntoIter<&'a T, 3>;

    fn into_iter(self) -> Self::IntoIter {
        let B { user, system, system32 } = self;

        [user, system, system32].into_iter()
    }
}


#[instrument(skip(browser_key))]
fn get_browser_exe_from_key(browser_key: RegKey, browser_name: &str) -> anyhow_ext::Result<PathBuf> {
    const EXE_KEY_PATH: &str = r"shell\open\command";

    let exe_key = browser_key
        .open_subkey(EXE_KEY_PATH)
        .inspect_err(|err| error!(%err, "Error opening {EXE_KEY_PATH} subkey of {browser_name} key"))
        .with_ctx(|| format!("opening {EXE_KEY_PATH} subkey"))?;

    const EXE_VALUE_NAME: &str = "";

    exe_key
        .get_value::<OsString, _>(EXE_VALUE_NAME)
        .map(super::unquote)
        .inspect_err(|err| error!(%err, "Error getting default value of {EXE_KEY_PATH} key"))
        .with_ctx(|| format!("getting exe from default value of {EXE_KEY_PATH}"))
}

pub fn get_browser_exe(browser_name: &str) -> IoResult<PathBuf> {
    let reg_path = format!(r"SOFTWARE\Clients\StartMenuInternet\{browser_name}\shell\open\command");

    let key = HKLM
        .open_subkey(&reg_path)
        .inspect_err(|err| error!(%err, "Error opening {reg_path} subkey of HKLM"))?;

    let exe_query = "";

    key
        .get_value::<OsString, _>(exe_query)
        .inspect_err(|err| error!(
            %err, "Error getting the exe value of {}",
            format!(r"HKLM\SOFTWARE\Clients\StartMenuInternet\{browser_name}\shell\open\command")
        ))
        .map(super::unquote)  
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_missing_subkey_returns_not_found() {
        let error_kind = HKLM
            .open_subkey(r"SOFTWARE\Clients\StartMenuInternet\__missing_key__")
            .expect_err("Test key should not exist")
            .kind();

        assert_eq!(error_kind, ErrorKind::NotFound);
    }
}