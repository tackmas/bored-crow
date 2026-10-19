use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::Arc;

use tracing::{debug, error, instrument, trace, warn};

use windows::core::{BOOL, PWSTR, Error as WinError, Result as WinResult};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Foundation::{CloseHandle, LPARAM, HANDLE, HWND, MAX_PATH, WPARAM};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_FORMAT , PROCESS_QUERY_LIMITED_INFORMATION, 
    TerminateProcess, QueryFullProcessImageNameW 
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOTOWNER, GetAncestor, GetLastActivePopup, GetWindowLongW,
    GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
    GWL_EXSTYLE, PostMessageW, WM_CLOSE, WS_EX_TOOLWINDOW,
};

use winreg::{HKLM, RegKey};

pub fn enum_visible_windows<F>(mut callback: F) -> WinResult<()>
where 
    F: FnMut(HWND)
{
    unsafe {
        let lparam = LPARAM((&raw mut callback).expose_provenance() as isize);

        EnumWindows(
			Some(enum_windows_callback::<F>),
			lparam,
		)
    }
}

// SAFETY: `lparam` must be a valid pointer to a value of F casted to a LPARAM 
// Any existing pointers to the value of F after the call to this function (or EnumWindows)
// are invalidated, and must not be used.
unsafe extern "system" fn enum_windows_callback<F>(hwnd: HWND, lparam: LPARAM) -> BOOL 
where 
    F: FnMut(HWND)
{
    let skip = BOOL(1);

    if !is_window_visible(hwnd) {
        return skip;
    }

    // SAFETY: This integer to reference conversion is guranteed to be sound by the enclosing function API
    let callback: &mut F = unsafe { &mut *(lparam.0 as *mut _) };

    callback(hwnd);

    skip
}

fn is_window_visible(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() 
        || is_cloaked(hwnd).unwrap_or(true)
        || GetWindowTextLengthW(hwnd) == 0
        {
            return false;
        }

        // source for the rest of the filtering:
        // https://stackoverflow.com/questions/7277366/why-does-enumwindows-return-more-windows-than-i-expected
        let mut hwnd_old = HWND(null_mut());
        let mut hwnd_try = GetAncestor(hwnd, GA_ROOTOWNER);

        while hwnd_try != hwnd_old {
            hwnd_old = hwnd_try;
            hwnd_try = GetLastActivePopup(hwnd_old);

            if IsWindowVisible(hwnd_try).as_bool() {
                if hwnd_old != hwnd {
                    return false;
                } else {
                    break;
                }
            }
        }

        if GetWindowLongW(hwnd, GWL_EXSTYLE) & WS_EX_TOOLWINDOW.0 as i32 != 0 {
            return false;
        }
    }
    true
}

pub fn exe_path_buf_from_hwnd(hwnd: HWND) -> WinResult<([u16; MAX_PATH as usize], usize)> {
    unsafe {
        let mut pid = 0u32;
        let is_err = GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0;

        if is_err {
            let err = WinError::from_thread();
            eprintln!("Error getting PID: {err}");
            return Err(err);
        }

        let process_handle = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(process_handle) => process_handle,
            Err(err) => {
                eprintln!("Error getting process handle: {err}");
                return Err(err);                
            }
        };       

        let mut exe_path_buf = [0u16; MAX_PATH as usize];
        let mut path_len = exe_path_buf.len() as u32;

        let res = {
            let win32_path_format = PROCESS_NAME_FORMAT(0);

            QueryFullProcessImageNameW(
                process_handle, win32_path_format, PWSTR(exe_path_buf.as_mut_ptr()), &mut path_len
            )
        };
            
        if let Err(err) = res {
            eprintln!("Error querying process image name: {err}");
            return Err(err)
        }

        if let Err(err) = CloseHandle(process_handle) {
            eprintln!("Error closing process handle: {err}");
            return Err(err);
        }

        Ok((exe_path_buf, path_len as usize))
    }
}

fn is_cloaked(hwnd: HWND) -> WinResult<bool> {
    let mut cloaked: u32 = 0;
    let res = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            std::mem::size_of::<u32>() as u32,
        )
    };  

    res.map(|_| cloaked != 0)  
}

#[must_use]
pub fn kill_exe_processes(
    exes_to_kill: &HashMap<PathBuf, u16>, browser_exes: &mut Vec<PathBuf>
) -> Option<PathBuf>
{
    let mut found_open_browser = None;

    find_and_kill_processes(|exe_path| {
        let val = exes_to_kill.contains_key(&exe_path);

        if let Some(idx) = browser_exes.iter().position(|browser_exe| *browser_exe == exe_path) {
            found_open_browser = Some(browser_exes.swap_remove(idx));
        }

        val
    });    

    found_open_browser
}

#[instrument(skip_all)]
pub fn find_and_kill_processes(mut find: impl FnMut(PathBuf) -> bool) {
    enum_visible_windows(|hwnd| {
        let Ok((exe_path_buf, path_len)) = exe_path_buf_from_hwnd(hwnd) else {
            return;
        };

        let exe_path = PathBuf::from(OsString::from_wide(&exe_path_buf[..path_len]));

        trace!(?exe_path);

        if find(exe_path) {
            kill_window(hwnd);
        }
    })
    .unwrap();
}

fn kill_window(hwnd: HWND) {
    let Err(err) = (unsafe {
        PostMessageW(Some(hwnd), WM_CLOSE, WPARAM::default(), LPARAM::default())
    }) else {
        return;
    };

    eprintln!("Error posting message: {err}");

    let hprocess = HANDLE::from(hwnd);

    if let Err(err) = unsafe { TerminateProcess(hprocess, 0) } {
        eprintln!("Error terminating process: {err}");
    }   
}


#[instrument]
pub fn get_browser_exes_on_system() -> Vec<PathBuf> {
    let mut browser_exe_paths = Vec::new();

    get_browser_key_and_name(|browser_key, browser_name| {
        if let Some(exe_path) = get_browser_exe_path_from_key(browser_key, &browser_name) {
            browser_exe_paths.push(exe_path);
        }
    });

    debug!(?browser_exe_paths);

    browser_exe_paths
}

pub fn get_browser_name(with_browser_exe_path: &Path) -> String {
    let mut browser = None;

    get_browser_key_and_name(|browser_key, browser_name| {
        let Some(browser_exe_path) = get_browser_exe_path_from_key(browser_key, &browser_name) else {
            return;
        };

        if with_browser_exe_path == browser_exe_path {
            if browser.is_none() {
                browser = Some(browser_name);
            } else {
                warn!("There exists more than one browser with the same exe path");
            }
        } 
    });

    browser.expect("Each browser exe path has a corresponding browser name")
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

fn get_browser_exe_path_from_key(browser_key: RegKey, browser_name: &str) -> Option<PathBuf> {
    let exe_path_key_path = r"shell\open\command";

    let Ok(exe_path_key) = browser_key
        .open_subkey(&exe_path_key_path)
        .inspect_err(|err| error!(%err, "Error opening {exe_path_key_path} subkey of {browser_name} key"))
    else {
        return None;
    };

    let exe_path_value = "";

    match exe_path_key.get_value::<OsString, _>(exe_path_value) {
        Ok(exe_path) => Some(super::unquote(exe_path)),
        Err(err) => {
            error!(%err, "Error getting default value of {exe_path_key_path} key");
            None
        }
    }
}

pub fn get_browser_exe(browser: &str) -> Result<PathBuf, io::Error> {
    let reg_path = format!(r"SOFTWARE\Clients\StartMenuInternet\{browser}\shell\open\command");

    let key = HKLM
        .open_subkey(&reg_path)
        .inspect_err(|err| error!(%err, "Error opening {reg_path} subkey of HKLM"))?;

    let exe_query = "";

    key
        .get_value::<OsString, _>(exe_query)
        .inspect_err(|err| error!(
            %err, "Error getting the exe value of {}",
            format!(r"HKLM\SOFTWARE\Clients\StartMenuInternet\{browser}\shell\open\command")
        ))
        .map(super::unquote)  
}

