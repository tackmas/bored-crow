
use std::array::{IntoIter};
use std::ffi::{OsString};
use std::io::{self, ErrorKind, Result as IoResult};
use std::path::{Path, PathBuf};
use std::sync::{Arc};

use const_format::{concatcp};

use tracing::{debug, error, instrument, warn};

use utils::anyhow_ext::{self, ContextExt};

use winreg::{HKCU, HKLM, RegKey};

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

#[derive(Clone, Debug)]
pub struct InstalledBrowserExes {
    brave: B<Option<PathBuf>>,
    chrome: B<Option<PathBuf>>,
    edge: B<Option<PathBuf>>,
    firefox: B<Option<PathBuf>>,
    opera_gx: B<Option<PathBuf>> 
}

impl InstalledBrowserExes {
    fn none() -> Self {
        Self {
            brave: B::none(),
            chrome: B::none(),
            edge: B::none(),
            firefox: B::none(),
            opera_gx: B::none()
        }
    }
    pub fn get() -> Self {
        let start_menu_internet_keys = B::start_menu_internet_keys().unwrap();
        let find = |browser_name: &str| start_menu_internet_keys
            .as_ref()
            .map(|start_menu_internet_key| find_browser_exe(&start_menu_internet_key, browser_name));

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

fn find_browser_exe(start_menu_internet_key: &RegKey, browser_name: &str) -> Option<PathBuf> {

    let key_names: Vec<_> = start_menu_internet_key
        .enum_keys()
        .filter_map(|key_name| {
            let key_name = key_name.unwrap();

            key_name
                .contains(browser_name)
                .then(|| {
                    let browser_key = match start_menu_internet_key.open_subkey(&key_name) {
                        Ok(b) => b,
                        err @ Err(_) => return Some(err)
                    };

                    
                })

        })
        .collect();

    let browser_key = start_menu_internet_key
        .open_subkey(&key_name)
        .ok()?;

    get_browser_exe_from_key(browser_key, browser_name)
}


#[derive(Debug, Clone)]
pub enum Exe {
    None,
    System(PathBuf),
    System32(PathBuf),
    User(PathBuf),
    User32(PathBuf),
    Multiple(B<Option<PathBuf>>)
}

impl From<B<Option<PathBuf>>> for Exe {
    fn from(b: B<Option<PathBuf>>) -> Self {
        let mut b = (&b)
            .into_iter()
            .flatten();


    }
}


#[derive(Clone, Debug)]
pub struct B<T> {
    user: T,
    system: T,
    system32: T
}

impl<T> B<T> {
    fn as_ref(&self) -> B<&T> {
        let Self { user, system, system32 } = self;
        B { user, system, system32 }        
    }
    fn map<U>(self, f: impl FnMut(T) -> U) -> B<U> {
        let Self { user, system, system32 } = self;
        let [user, system, system32] = [user, system, system32].map(f);
        B { user, system, system32 }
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

struct StartMenuInternetKey(RegKey);

impl StartMenuInternetKey {
    fn all() -> io::Result<B<Self>> {
        let [a, b, c] = START_MENU_INTERNET_KEY_PATHS
            .map(|(hive, hive_name, key_path)| {
                hive
                    .open_subkey(key_path)
                    .map(Self)
                    .inspect_err(|err| error!(?err, "Error opening {key_path} of {hive_name}"))
            });

        Ok(B {
            user: c?,
            system: a?,
            system32: b?
        })       
    }
}



#[derive(Debug, Clone, Eq, Ord, PartialEq, PartialOrd)]
pub struct BrowserExe(PathBuf);

impl BrowserExe {


    #[instrument]
    pub fn all_on_system() -> Vec<Self> {
        let mut browser_exes = Vec::new();

        enumerate_browser_keys_and_names(|browser_key, browser_name| {
            if let Some(exe) = get_browser_exe_from_key(browser_key, &browser_name) {
                browser_exes.push(Self(exe));
            }
        });

        debug!(?browser_exes);

        browser_exes
    }   
    pub fn find_exe_on_system(name: &str) -> IoResult<Self> {
        let reg_path = format!(r"{START_MENU_INTERNET_KEY}\{name}\shell\open\command");
        
        let key = HKLM
            .open_subkey(&reg_path)
            .inspect_err(|err| error!(%err, "Error opening {reg_path} subkey of HKLM"))?;

        let exe_query = "";

        key
            .get_value::<OsString, _>(exe_query)
            .inspect_err(|err| error!(
                %err, "Error getting the exe value of {}",
                format!(r"HKLM\SOFTWARE\Clients\StartMenuInternet\{name}\shell\open\command")
            ))
            .map(|browser_exe| {
                let browser_exe = super::unquote(browser_exe);
                Self(browser_exe)
            })              

    }

    pub fn find_exe_on_system2(name: &str) -> io::Result<Self> {
        let reg_path = format!(r"{START_MENU_INTERNET_KEY}\{name}\shell\open\command");

        for (hive, hive_str) in RELEVANT_HIVES {
            let key = match hive.open_subkey(&reg_path) {
                Ok(key) => key,
                Err(err) if err.kind() == ErrorKind::NotFound => {
                    debug!("{reg_path} is missing in {hive_str}");
                    continue;
                }
                Err(err) => {
                    error!(?err, "Error opening {reg_path} subkey of {hive_str}");
                    return Err(err);
                }
            };

            const EXE_VALUE_NAME: &str = "";

            return key
                .get_value::<OsString, _>(EXE_VALUE_NAME)
                .inspect_err(|err| 
                    error!(?err, "Error querying exe from reg key ({})", format!(r"{hive_str}{reg_path}"))
                )
                .map(|browser_exe| {
                    let browser_exe = super::unquote(browser_exe);
                    Self(browser_exe)
                }); 
        }

        Err(ErrorKind::NotFound.into())
    }

    pub fn into_inner(self) -> PathBuf {
        self.0
    }
    pub fn as_path_buf(&self) -> &PathBuf {
        &self.0
    }
    pub fn name(&self) -> String {
        let mut browser = None;

        enumerate_browser_keys_and_names(|browser_key, browser_name| {
            let Some(browser_exe) = get_browser_exe_from_key(browser_key, &browser_name) else {
                return;
            };

            if self.0 != browser_exe {
                return;
            }

            if browser.is_none() {
                browser = Some(browser_name);
            } else {
                warn!("There exists more than one browser with the same exe");
            }
        });

        browser.expect("Each browser exe has a corresponding browser name")        
    }     
}

impl AsRef<PathBuf> for BrowserExe {
    fn as_ref(&self) -> &PathBuf {
        self.as_path_buf()
    }
} 

fn open_start_menu_internet_keys() -> io::Result<(RegKey, RegKey, RegKey)> {

    let [a, b, c] = START_MENU_INTERNET_KEY_PATHS
        .map(|(hive, hive_name, key_path)| {
            hive
                .open_subkey(key_path)
                .inspect_err(|err| error!(?err, "Error opening {key_path} of {hive_name}"))
        });

    Ok((a?, b?, c?))
}

#[derive(Debug)]
struct BrowserKey(RegKey);

impl BrowserKey {
    fn get_exe(&self, browser_name: &str) -> anyhow_ext::Result<PathBuf> {
        const EXE_KEY_PATH: &str = r"shell\open\command";

        let exe_key = self.0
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
}


fn enumerate_browser_keys_and_names(mut callback: impl FnMut(RegKey, String)) {
    let browser_keys_path = r"SOFTWARE\Clients\StartMenuInternet";

    for (hive, hive_str) in RELEVANT_HIVES {
        let Ok(browser_keys) = hive
            .open_subkey(START_MENU_INTERNET_KEY)
            .inspect_err(|err| error!(%err, "Error opening {browser_keys_path} subkey of {hive_str}"))
        else {
            return;
        };

        for browser_key_name in browser_keys.enum_keys() {
            let Ok(browser_key_name) = browser_key_name
                .inspect_err(|err| error!(%err, "Error enumerating one of the browser keys"))
            else {
                continue;
            };

            let Ok(browser_key) = browser_keys
                .open_subkey(&browser_key_name)
                .inspect_err(|err| error!(%err, "Error opening {browser_key_name} subkey of {browser_keys_path} subkey of {hive_str}"))
            else {
                continue;
            };

            callback(browser_key, browser_key_name)
        }        
    }

}

/// Only HKCU and HKLM is enumerated
fn enum_hives(mut callback: impl FnMut(&RegKey, &'static str)) {
    for (hive, hive_str) in [(HKLM, "HKLM"), (HKCU, "HKCU")] {
        callback(hive, hive_str)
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