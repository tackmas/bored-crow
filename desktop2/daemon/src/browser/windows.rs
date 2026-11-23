
use std::ffi::{OsString};
use std::io::{Result as IoResult};
use std::path::{Path, PathBuf};
use std::sync::{Arc};

use tracing::{debug, error, instrument, warn};

use winreg::{HKLM, RegKey};

#[derive(Debug, Clone, Eq, Ord, PartialEq, PartialOrd)]
pub struct BrowserExe(PathBuf);

impl BrowserExe {
    #[instrument]
    pub fn all_on_system() -> Vec<Self> {
        let mut browser_exes = Vec::new();

        get_browser_key_and_name(|browser_key, browser_name| {
            if let Some(exe) = get_browser_exe_from_key(browser_key, &browser_name) {
                browser_exes.push(Self(exe));
            }
        });

        debug!(?browser_exes);

        browser_exes
    }   
    pub fn find_name_on_system(name: &str) -> IoResult<Self> {
        let reg_path = format!(r"SOFTWARE\Clients\StartMenuInternet\{name}\shell\open\command");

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
    pub fn into_inner(self) -> PathBuf {
        self.0
    }
    pub fn as_path_buf(&self) -> &PathBuf {
        &self.0
    }
    pub fn name(&self) -> String {
        let mut browser = None;

        get_browser_key_and_name(|browser_key, browser_name| {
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


fn get_browser_key_and_name(mut callback: impl FnMut(RegKey, String)) {
    let browser_keys_path = r"SOFTWARE\Clients\StartMenuInternet";

    let Ok(browser_keys) = HKLM
        .open_subkey(browser_keys_path)
        .inspect_err(|err| error!(%err, "Error opening {browser_keys_path} subkey of HKLM"))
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
            .inspect_err(|err| error!(%err, "Error opening {browser_key_name} subkey of {browser_keys_path} subkey of HKLM"))
        else {
            continue;
        };

        callback(browser_key, browser_key_name)
    }

}

fn get_browser_exe_from_key(browser_key: RegKey, browser_name: &str) -> Option<PathBuf> {
    let exe_key_path = r"shell\open\command";

    let Ok(exe_key) = browser_key
        .open_subkey(&exe_key_path)
        .inspect_err(|err| error!(%err, "Error opening {exe_key_path} subkey of {browser_name} key"))
    else {
        return None;
    };

    const QUERY_EXE_VALUE: &str = "";

    match exe_key.get_value::<OsString, _>(QUERY_EXE_VALUE) {
        Ok(exe_path) => Some(super::unquote(exe_path)),
        Err(err) => {
            error!(%err, "Error getting default value of {exe_key_path} key");
            None
        }
    }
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
