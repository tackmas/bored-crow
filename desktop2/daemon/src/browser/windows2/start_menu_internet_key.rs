

use std::io::{self};
use std::ffi::{OsString};
use std::path::{PathBuf};

use tracing::{error, instrument};

use utils::anyhow_ext::{self, ContextExt};

use winreg::{RegKey};

use super::{B, START_MENU_INTERNET_KEY_PATHS};

pub struct StartMenuInternetKey(RegKey);

impl StartMenuInternetKey {
    pub fn all() -> io::Result<B<Self>> {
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

    pub fn get_browser_exe(&self, browser_name: &str) -> anyhow_ext::Result<Option<PathBuf>> {
        let mut browser_exe = None;

        for key_name in self.0.enum_keys() {
            let key_name = key_name.with_ctx(|| "enumerating StartMenuInternet subkeys")?;

            if key_name.contains(browser_name) {
                let browser_key = self.0
                    .open_subkey(&key_name)
                    .with_ctx(|| format!("opening {key_name} of StartMenuInternet"))?;

                browser_exe = Some(get_browser_exe_from_key(&browser_key, browser_name)?);

                break;                
            } 
        }

        Ok(browser_exe)
    }
}

#[instrument(skip(browser_key))]
fn get_browser_exe_from_key(browser_key: &RegKey, browser_name: &str) -> anyhow_ext::Result<PathBuf> {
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