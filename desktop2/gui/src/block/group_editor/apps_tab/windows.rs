//! This module exclusively uses the `W`-suffixed (wide) variants of Windows API
//! functions (e.g. `CreateFileW`, `GetModuleFileNameW`). As a result, all string
//! buffers exchanged with the OS in this module are UTF-16 and can be assumed
//! to decode validly

use std::io::Write;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirEntry, OpenOptions};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null_mut};
use std::sync::Arc;

use bytes::Bytes;

use daemon::{enum_visible_windows, exe_path_buf_from_hwnd};

use iced::widget::image::Handle;

use win32_version_info::VersionInfo;

use windows::core::{BOOL, Error as WinError, HSTRING, Interface, PCWSTR, PWSTR, w, Result as WinResult};
use windows::Win32::Foundation::{CloseHandle, HWND, MAX_PATH, LPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize,
    IPersistFile,
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
};

use windows::Win32::UI::Shell::{IShellLinkW, ShellLink, SLGP_SHORTPATH};


use windows_icons::IconSize;

use super::{App, IncorporableApp, IncorporableApps};


pub fn list_installed_apps() -> Vec<IncorporableApp> {
    let guessed_average_app_count = 30;
    let mut incorporable_apps = Vec::with_capacity(guessed_average_app_count);

    fn recursive(path_buf: &mut PathBuf, apps: &mut Vec<IncorporableApp>) {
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
    fn handle_lnk(path_to_lnk: &Path, lnk_name: &OsStr, incorporable_apps: &mut Vec<IncorporableApp>) {
        unsafe {
            let exe_path = {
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
                let no_dialog_window = HWND(null_mut());
                if let Err(err) = shell_link.Resolve(no_dialog_window, 0) {
                    eprintln!("Error resolving shell link: {err}");
                    return;
                }

                let mut exe_path_buf = [0u16; MAX_PATH as usize];
                let no_additional_data = null_mut();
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
                || exe_path_already_exists(incorporable_apps, exe_path_as_wide) {
                    return;
                }

                <Arc<Path> as From<PathBuf>>::from(PathBuf::from(OsString::from_wide(exe_path_as_wide)))
            };

            // FIXME: return default icon if Err. also optimzation maybe available; this function
            // is expensive as hell
            let icon = match fetch_icon_in_bytes(exe_path.as_ref()) {
                Ok(icon_in_bytes) => icon_in_bytes,
                Err(err) => {
                    eprintln!("Error getting icon from lnk;\nPath to lnk: {path_to_lnk:?};\nErr: {err:?}");

                    return;
                }               
            };

            let name = lnk_name
                .to_string_lossy()
                .to_string();

            let app = App::from(name, exe_path, icon);
            let incorporable_app = IncorporableApp::new_with(app);

            incorporable_apps.push(incorporable_app);
        }
    }    

    let mut root = PathBuf::from(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs");

    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap(); }

    recursive(&mut root, &mut incorporable_apps);

    unsafe { CoUninitialize(); }

    incorporable_apps.sort_by(|a, b| daemon::ordering_by_alphabetical(&a.inner.name, &b.inner.name));

    incorporable_apps
}

pub fn list_running_apps(incorporable_apps: &mut IncorporableApps) {
    enum_visible_windows(|hwnd| {
        let exe_path = {
            let (exe_path_buf, path_len) = match exe_path_buf_from_hwnd(hwnd) {
                Ok((exe_path_buf, path_len)) => (exe_path_buf, path_len),
                Err(err) => {
                    eprintln!("`exe_path_buf_from_hwnd` returned a error: {err}");

                    return;
                }
            };

            let exe_path_as_wide = &exe_path_buf[..path_len];

            if exe_path_already_exists(incorporable_apps.running_apps(), exe_path_as_wide) {
                return;
            }

            <Arc<Path> as From<PathBuf>>::from(PathBuf::from(OsString::from_wide(exe_path_as_wide)))
        };
        let name = get_file_elegant_name(exe_path.as_ref())
            .expect("`exe_path` resolves to a executable file");

        let icon = match fetch_icon_in_bytes(exe_path.as_ref()) {
            Ok(icon_in_bytes) => icon_in_bytes,
            Err(err) => {
                eprintln!("Error getting icon from lnk;\nPath to lnk: {exe_path:?};\nErr: {err:?}");

                return;
            }               
        };

        let app = App::from(name, exe_path, icon);
        let incorporable_app = IncorporableApp::new_with(app);

        incorporable_apps.inner.push(incorporable_app);        
    })
    .unwrap()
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

pub fn fetch_icon_in_bytes(path_to_icon: &Path) -> Result<Handle, Box<dyn Error>> {
    windows_icons::get_icon_by_path_with_size(path_to_icon, IconSize::Small)
        .map(|icon| {
            let (width, height) = icon.dimensions();
            let bytes = Bytes::from(icon.into_vec());
            Handle::from_rgba(width, height, bytes)
        })
}

// This function return None if `path_to_file` resolves to a invalid name (`.` & `..`),
// otherwise Some(..)
pub fn get_file_elegant_name(path_to_file: &Path) -> Option<String> {
    match VersionInfo::from_file(path_to_file) {
        Ok(version_info) => {
            if version_info.file_description.is_empty() {
                file_name_from_path(path_to_file)
            } else {
                Some(version_info.file_description)
            }
        },
        Err(_) => file_name_from_path(path_to_file)
    }
}

pub fn file_name_from_path(path_to_file: &Path) -> Option<String> {
    path_to_file
        .file_name()
        .map(|path_to_file| {
            path_to_file.to_string_lossy().to_string()
        })
}

fn exe_path_already_exists(
    incorporable_apps: &[IncorporableApp], exe_path_as_wide: &[u16]
) -> bool {
    incorporable_apps
        .iter()
        .any(|incorporable_app| {
            incorporable_app.inner
                .exe_path
                .as_os_str()
                .encode_wide()
                .eq(exe_path_as_wide.iter().copied())
        })   
}



/*
    fn if_lnk(lnk_name: &OsStr, abs_path_to_lnk: &Path, apps: &mut Vec<App>) {
        let lnk = match Lnk::try_from(abs_path_to_lnk) {
            Ok(lnk) => lnk,
            Err(err) => {
                eprintln!("Error getting lnk from path;\nPath: {:?};\nErr: {},", abs_path_to_lnk, err);

                return;               
            }
        };

        let exe_path = match lnk.link_info.local_base_path
            .or(lnk.link_info.local_base_path_unicode) 
            .or_else(|| lnk.string_data.relative_path.map(|relative_path_to_target| {
                println!("{:?}", lnk.header.link_flags.contains(LinkFlags::HAS_LINK_TARGET_ID_LIST));

                let abs_path_to_target = 
                    lnk_target_relative_to_absolute_path(abs_path_to_lnk, &relative_path_to_target);

                abs_path_to_target.to_string_lossy().to_string()
            }))
        {
            Some(exe_path) if !exe_path.starts_with(r"C:\Windows") => exe_path,
            Some(_) => return,
            None => {
                eprintln!("No exe path found for lnk (Path to lnk: {:?})", abs_path_to_lnk);

                return;               
            }
        };

        let name = lnk_name.to_string_lossy();

        // FIXME: return default icon if Err
        let icon = match systemicons::get_icon(&abs_path_to_lnk.to_string_lossy(), 32)
            .map(Bytes::from) 
        {
            Ok(icon) => icon,
            Err(err) => {
                eprintln!("Error getting icon from lnk;\nPath to lnk: {abs_path_to_lnk:?};\nErr: {err:?}");

                return;
            }
        };
        let app = App::from(name.to_string(), exe_path, icon);
        
        apps.push(app);
    } 

fn lnk_target_relative_to_absolute_path(abs_path_to_lnk: &Path, relative_path_to_target: &Path) -> PathBuf {
    match abs_path_to_lnk
        .parent()
        .expect(".lnk is a file, therefore it must always have a parent directory")
        .join(relative_path_to_target)
        .canonicalize() 
    {
        Ok(abs_path_to_target) => abs_path_to_target,
        Err(err) => {
            panic!(
                "Error canonicalizing path; \
                \nErr: {err}; \
                \nPath to lnk: {abs_path_to_lnk:?}; \
                \nRelative path to target: {relative_path_to_target:?}"
            );
        }
    }
}

 fn get_system_code_page() -> Result<Encoding, ()> {
    match unsafe { GetACP() } {
        874 => Ok(WINDOWS_874),
        1200 => Ok(UTF_16LE),
        1250 => Ok(WINDOWS_1250),
        1251 => Ok(WINDOWS_1251),
        1252 => Ok(WINDOWS_1252),
        1253 => Ok(WINDOWS_1253),
        1254 => Ok(WINDOWS_1254),
        1255 => Ok(WINDOWS_1255),
        1256 => Ok(WINDOWS_1256),
        1257 => Ok(WINDOWS_1257),
        1258 => Ok(WINDOWS_1258),
        _ => Err(())
    }
}   
            // FIXME: return default icon if Err. also optimzation maybe available; this function
            // is expensive as hell
            let icon_in_bytes = match fetch_icon_in_bytes(&exe_path) {
                Ok(icon_in_bytes) => icon_in_bytes,
                Err(err) => {
                    eprintln!("Error getting icon from lnk;\nPath to lnk: {path_to_lnk:?};\nErr: {err:?}");

                    return;
                }               
            };
*/

