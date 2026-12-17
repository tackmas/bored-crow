
use std::ffi::{OsString};
use std::path::{PathBuf};

use tracing::{error};

use utils::anyhow_ext::{self, ContextExt};

use winreg::{RegKey};

use super::{StartMenuInternetKey, unquote};


#[derive(Debug)]
pub struct BrowserKey(RegKey);

impl BrowserKey {
    pub fn get(start_menu_internet_key: StartMenuInternetKey, browser_name: &str) -> Self {


        todo!()
    } 

    pub fn get_exe(&self, browser_name: &str) -> anyhow_ext::Result<PathBuf> {
        const EXE_KEY_PATH: &str = r"shell\open\command";

        let exe_key = self.0
            .open_subkey(EXE_KEY_PATH)
            .inspect_err(|err| error!(%err, "Error opening {EXE_KEY_PATH} subkey of {browser_name} key"))
            .with_ctx(|| format!("opening {EXE_KEY_PATH} subkey"))?;

        const EXE_VALUE_NAME: &str = "";

        exe_key
            .get_value::<OsString, _>(EXE_VALUE_NAME)
            .map(unquote)
            .inspect_err(|err| error!(%err, "Error getting default value of {EXE_KEY_PATH} key"))
            .with_ctx(|| format!("getting exe from default value of {EXE_KEY_PATH}"))        
    }
}

pub struct BrowserExe(PathBuf);

impl BrowserExe {
    fn 
}