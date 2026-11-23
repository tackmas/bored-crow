
use std::ffi::{OsStr};
use std::fs::{self};
use std::path::{Path, PathBuf};
use std::ptr::{self};
use std::sync::{Arc};

use win32_version_info::VersionInfo;

use windows::core::{BOOL, Error as WinError, HSTRING, Interface, PCWSTR, PWSTR, w, Result as WinResult};
use windows::Win32::Foundation::{CloseHandle, HWND, MAX_PATH, LPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize,
    IPersistFile,
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
};

use windows::Win32::UI::Shell::{IShellLinkW, ShellLink, SLGP_SHORTPATH};

use super::{App2};


fn list_installed_apps() -> Vec<App2> {
    const GUESSED_AVERAGE_APP_COUNT: usize = 30;
    let mut apps = Vec::with_capacity(GUESSED_AVERAGE_APP_COUNT);

    let mut root = PathBuf::from(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs");

    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap(); }

    recursive(&mut root, &mut apps);

    unsafe { CoUninitialize(); }

    apps
}

fn recursive(path_buf: &mut PathBuf, apps: &mut Vec<(String, PathBuf)>) {
    let dir_entries = match fs::read_dir(&path_buf) {
        Ok(dir_entries) => dir_entries,
        Err(err) => {
            eprintln!("Error reading directory: {:?}; Err: {}", path_buf, err);
            return;
        } 
    };

    let guessed_max_component_path_len = 30;
    path_buf.reserve(guessed_max_component_path_len);

    for entry in dir_entries.filter_map(Result::ok) {
        let file_name = entry.file_name();

        path_buf.push(&file_name);

        let extension = {
            let file_name: &Path = file_name.as_ref();
            file_name.extension()
        };

        if extension == Some(OsStr::new("lnk")) {
            let lnk_name = {
                let as_path: &Path = file_name.as_ref();

                as_path.file_prefix().expect(
                    "A prefix always exists since it is derived from a valid, existing entry"
                )
            };

            handle_lnk(path_buf, &lnk_name, apps);
        } else if is_relevant_dir(entry, &file_name) {
            recursive(path_buf, apps);
        }

        path_buf.pop();
    }
}


// COM must be initialized on the calling thread. Otherwise the function will not work
fn handle_lnk(path_to_lnk: &Path, lnk_name: &OsStr, apps: &mut Vec<(String, PathBuf)>) {
    unsafe {
        let exe = {
            // Create the ShellLink COM object, ask for the IShellLinkW interface.
            let Ok(shell_link): WinResult<IShellLinkW> = 
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) else { return; };

            // Load the .lnk file's bytes via IPersistFile.
            let Ok(persist_file): WinResult<IPersistFile> = 
                shell_link.cast() else { return; };

            let wide_path = HSTRING::from(path_to_lnk);
            if let Err(err) = persist_file.Load(PCWSTR(wide_path.as_ptr()), STGM_READ) {
                eprintln!("Error loading into IPersistFile: {err}");
                return;
            }

            // Resolve the shell link in case is has been renamed/moved
            let no_dialog_window = HWND(ptr::null_mut());
            if let Err(err) = shell_link.Resolve(no_dialog_window, 0) {
                eprintln!("Error resolving shell link: {err}");
                return;
            }

            let mut exe_path_buf = [0u16; MAX_PATH as usize];
            let no_additional_data = ptr::null_mut();
            let default_path_info_flag = 0;
            if let Err(err) = shell_link.GetPath(&mut exe_path_buf, no_additional_data, default_path_info_flag) {
                eprintln!("Error getting path: {err}");
                return;
            }
            
            // Find the length of the path (UTF-16)
            let path_len = exe_path_buf.iter()
                .position(|&c| c == 0)
                .unwrap_or(exe_path_buf.len());

            let exe_path_as_wide = &exe_path_buf[..path_len];

            if !exe_path_as_wide.ends_with(w!(".exe").as_wide()) 
            || super::exe_path_already_exists(includable_apps, exe_path_as_wide) {
                return;
            }

            PathBuf::from(OsString::from_wide(exe_path_as_wide))
        };


        /*
        let icon = match fetch_icon_in_bytes(exe.as_ref()) {
            Ok(icon_in_bytes) => icon_in_bytes,
            Err(err) => {
                eprintln!("Error getting icon from lnk;\nPath to lnk: {path_to_lnk:?};\nErr: {err:?}");

                return;
            }               
        };
        */

        let name = lnk_name
            .to_string_lossy()
            .to_string();

        apps.push((name, exe));
    }
}    

fn is_relevant_dir(dir_entry: DirEntry, file_name: &OsStr) -> bool {
    match dir_entry.file_type() {
        Ok(file_type) => {
            file_type.is_dir() && file_name != OsStr::new("Windows Kits") 
        },
        Err(err) => {
            eprintln!("Error getting file type of dir entry: {:?}; Err: {}", dir_entry, err);
            
            false
        }
    }
}
