use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{Error as IoError, Result as IoResult};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::Arc;

use tracing::{debug, error, instrument, trace, warn};

use windows::core::{BOOL, HRESULT, PWSTR, Error as WinError, Result as WinResult};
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

use super::{Exe};   

#[derive(Debug, Clone, Copy)]
pub struct WindowHandle(HWND);

impl WindowHandle {
    pub fn into_inner(self) -> HWND {
        self.0
    }
    pub fn exe(self) -> IoResult<PathBuf> {
        unsafe {
            let mut pid = 0u32;
            let is_err = GetWindowThreadProcessId(self.0, Some(&mut pid)) == 0;

            if is_err {
                let err = WinError::from_thread();
                eprintln!("Error getting PID: {err}");
                return Err(win_into_io_error(err));
            }

            let process_handle = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                Ok(process_handle) => process_handle,
                Err(err) => {
                    eprintln!("Error getting process handle: {err}");
                    return Err(win_into_io_error(err));                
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
                return Err(win_into_io_error(err));
            }

            if let Err(err) = CloseHandle(process_handle) {
                eprintln!("Error closing process handle: {err}");
                return Err(win_into_io_error(err));
            }
            
            let exe = PathBuf::from(OsString::from_wide(&exe_path_buf[..path_len as usize]));

            Ok(exe)
        }        
    }
    pub fn kill(self) -> IoResult<()> {
        unsafe { PostMessageW(Some(self.0), WM_CLOSE, WPARAM::default(), LPARAM::default()) }
            .map_err(win_into_io_error)
    }
    pub fn force_kill(self) -> IoResult<()> {
        let hprocess = HANDLE::from(self.0);

        unsafe { TerminateProcess(hprocess, 0) } 
            .map_err(win_into_io_error)
    }
}

fn win_into_io_error(win_error: WinError) -> IoError {
    let hres = HRESULT::from(win_error);
    IoError::from_raw_os_error(hres.0)
}

pub fn enum_visible_windows<F>(mut callback: F) -> IoResult<()>
where 
    F: FnMut(WindowHandle)
{
    // SAFETY: `enum_windows_callback` is explicity given the concrete type of `callback` (F).
    // `callback` is dropped after the call to `EnumWindows`
    unsafe {
        let lparam = LPARAM((&raw mut callback).expose_provenance() as isize);

        EnumWindows(
			Some(enum_windows_callback::<F>),
			lparam,
		)
        .map_err(win_into_io_error)
    }
}

// SAFETY: `lparam` must be a valid pointer to a value of F casted to a LPARAM 
// Any existing pointers to the value of F after the call to this function (or EnumWindows)
// are invalidated, and must not be used.
unsafe extern "system" fn enum_windows_callback<F>(hwnd: HWND, lparam: LPARAM) -> BOOL 
where 
    F: FnMut(WindowHandle)
{
    let skip = BOOL(1);

    if !is_window_visible(hwnd) {
        return skip;
    }

    // SAFETY: This integer to reference conversion is guranteed to be sound by the enclosing function API
    let callback: &mut F = unsafe { &mut *(lparam.0 as *mut F) };

    callback(WindowHandle(hwnd));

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
