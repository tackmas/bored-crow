

use std::borrow::{Cow};
use std::io::{self, ErrorKind, Write};
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirEntry, File, OpenOptions};
use std::mem::{self, MaybeUninit};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null_mut};
use std::sync::Arc;
use std::time::{SystemTime};

use bytes::Bytes;

use daemon::enum_visible_windows::{enum_visible_windows, WindowHandle};

use iced::widget::image::Handle;

use image::{DynamicImage, ImageError, RgbaImage};

use parselnk::{Lnk};

use thiserror::Error;

use tokio::task::{self, JoinHandle};

use tracing::{error};

use utils::anyhow_ext::{self, ContextExt};

use win32_version_info::VersionInfo;

use windows::core::{BOOL, BSTR, Error as WinError, HSTRING, Interface, PCWSTR, PWSTR, w, Result as WinResult};
use windows::Win32::Foundation::{CloseHandle, HWND, MAX_PATH, LPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAP, BITMAPINFOHEADER, BI_RGB, 
    GetBitmapBits, GetDC, GetObjectW, HBITMAP, HDC, HGDIOBJ,
    ReleaseDC
};
use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize,
    IPersistFile,
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink, SHFILEINFOW, SHGetFileInfoW, SHGFI_ICON, SLGP_SHORTPATH};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

use windows_icons::IconSize;

use xxhash_rust::xxh3;

use super::{App2};

#[derive(Debug, Clone)]
pub struct InstalledAppKey<T> {
    lnk: T,
}

impl<T: AsRef<Path>> InstalledAppKey<T> {
    pub(super) fn from(lnk: T) -> Self {
        Self {
            lnk
        }
    }
    pub fn to_owned(&self) -> InstalledAppKey<PathBuf> {
        InstalledAppKey::from(self.lnk.as_ref().to_path_buf())
    }
    pub fn as_path(&self) -> &Path {
        self.lnk.as_ref()
    }
    pub fn app_name(&self) -> Cow<'_, str> {
        self.lnk.as_ref().file_prefix().unwrap().to_string_lossy()
    }
    pub fn get_app(&self) -> io::Result<Option<App2>> {
        // Create the ShellLink COM object, ask for the IShellLinkW interface.
        let shell_link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
            .inspect_err(|err| 
                error!(?err, "Error creating ShellLink COM object and asking for the IShellLinkW interface")
            )?;

        // Load the .lnk file's bytes via IPersistFile.
        let persist_file: IPersistFile = shell_link.cast()
            .inspect_err(|err| error!(?err))?;

        let wide_path = HSTRING::from(self.lnk.as_ref().as_os_str());
        unsafe { persist_file.Load(PCWSTR(wide_path.as_ptr()), STGM_READ) }
            .inspect_err(|err| error!(?err))?;

        // Resolve the shell link in case is has been renamed/moved
        let no_dialog_window = HWND(null_mut());
        unsafe { shell_link.Resolve(no_dialog_window, 0) }
            .inspect_err(|err| error!(?err))?;

        let mut exe_path_buf = [0u16; MAX_PATH as usize];
        let no_additional_data = null_mut();
        let default_path_info_flag = 0;
        unsafe { shell_link.GetPath(&mut exe_path_buf, no_additional_data, default_path_info_flag) }
            .inspect_err(|err| error!(?err))?;
        
        // Find the length of the path (UTF-16)
        let path_len = exe_path_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(exe_path_buf.len());

        let exe_as_wide = &exe_path_buf[..path_len];

        let is_exe = 'b: {
            let exe_extension = w!(".exe");
            let exe_extension = unsafe { exe_extension.as_wide() };

            let Some(mut extension) = exe_as_wide.last_chunk().copied() else {
                break 'b false;
            };

            super::to_ascii_lowercase(&mut extension);

            extension == exe_extension
        };

        if !is_exe {
            return Ok(None)
        }

        let name = self.app_name().into();
        let exe = PathBuf::from(OsString::from_wide(exe_as_wide)).into();

        let app = App2::from(name, exe);

        Ok(Some(app))
    }
    pub fn get_app2(&self) -> anyhow_ext::Result<Option<App2>> {
        let Lnk { string_data, link_info, extra_data, .. } = lnk(&self.lnk)?;
        
        let exe = link_info.local_base_path_unicode
            .or_else(|| link_info.common_path_suffix_unicode)
            .or_else(|| link_info.local_base_path)
            .or_else(|| link_info.common_path_suffix);

        let exe = match exe {
            Some(exe) => PathBuf::from(exe),
            None => {
                let rel_path = string_data.relative_path
                    .ok_or_else(|| format!("No path to lnk target found {}", self.app_name()))?;

                if rel_path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case(OsStr::new("exe"))) 
                {
                    return Ok(None)
                }

                let abs_path = self.lnk.as_ref().join(rel_path);

                abs_path
                    .canonicalize()
                    .with_ctx(|| format!("Failed to canonicalize {}", abs_path.display()))?
            }
        };

        let name = self.app_name().into();

        let app = App2::from(name, exe.into());

        Ok(Some(app))        
    }
    pub fn get_icon(&self) -> anyhow_ext::Result<Option<RgbaImage>> {
        let Lnk { string_data, .. } = lnk(&self.lnk)?;
        let Some(icon_location) = string_data.icon_location else { return Ok(None) };

        let icon = windows_icons::get_icon_by_path_with_size(&icon_location, IconSize::Small)
            .map_err(|err| err.to_string())?;

        Ok(Some(icon))
    }
    pub fn get_icon2(&self) -> anyhow_ext::Result<RgbaImage> {
        let lnk_as_wide: Vec<_> = self.lnk
            .as_ref()
            .as_os_str()
            .encode_wide()
            .collect();

        if lnk_as_wide.len() > MAX_PATH as usize {
            return Err("Lnk path is too large".into());
        }

        let lnk_as_bstr = BSTR::from_wide(&lnk_as_wide);
        let mut shfileinfow = SHFILEINFOW::default();
        let size = mem::size_of::<SHFILEINFOW>() as u32;

        // This value does not matter; can be anything
        const IGNORE: FILE_FLAGS_AND_ATTRIBUTES = FILE_FLAGS_AND_ATTRIBUTES("holy schmoly".len() as u32);
        
        let res = unsafe {
            SHGetFileInfoW(&lnk_as_bstr, IGNORE, Some(&raw mut shfileinfow), size, SHGFI_ICON)
        };
        if res == 0 {
            return Err("Failed to get HICON from lnk".into())
        }

        unsafe { hicon_to_image(shfileinfow.hIcon) }
            .with_ctx(|| format!("Failed to convert HICON to image"))
    }
}

impl InstalledAppKey<PathBuf> {
    pub fn into_inner(self) -> PathBuf {
        self.lnk
    }
    pub fn to_ref(&self) -> InstalledAppKey<&Path> {
        InstalledAppKey::from(&self.lnk)
    } 
}


fn lnk(lnk_file_path: impl AsRef<Path>) -> anyhow_ext::Result<Lnk> {
    let lnk_file_path = lnk_file_path.as_ref();
    let mut lnk_file = File::open(lnk_file_path)
        .with_ctx(|| format!("Failed to open file {}", lnk_file_path.display()))?;

    Lnk::new(&mut lnk_file)
        .with_ctx(|| format!("Failed to create a lnk structure from {}", lnk_file_path.display()))   
}



unsafe fn hicon_to_image(hicon: HICON) -> windows::core::Result<RgbaImage> {

    let bitmap_size_i32 = i32::try_from(mem::size_of::<BITMAP>()).unwrap();
    let biheader_size_u32 = u32::try_from(mem::size_of::<BITMAPINFOHEADER>()).unwrap();
    let mut icon_info = ICONINFO {
        fIcon: BOOL(0),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: HBITMAP::default(),
        hbmColor: HBITMAP::default(),
    };
    unsafe { GetIconInfo(hicon, &mut icon_info) }?;
    let mut bitmap: MaybeUninit<BITMAP> = MaybeUninit::uninit();

    let result = unsafe { GetObjectW(
        HGDIOBJ::from(icon_info.hbmColor),
        bitmap_size_i32,
        Some(bitmap.as_mut_ptr() as _)
    )};

    if result != bitmap_size_i32 {
        return Err(WinError::empty());
    };

    let bitmap = unsafe { bitmap.assume_init_ref() };
    
    let width_u32 = u32::try_from(bitmap.bmWidth).unwrap();
    let height_u32 = u32::try_from(bitmap.bmHeight).unwrap();
    let width_usize = usize::try_from(bitmap.bmWidth).unwrap();
    let height_usize = usize::try_from(bitmap.bmHeight).unwrap();
    let buf_size = width_usize
        .checked_mul(height_usize)
        .and_then(|size| size.checked_mul(4))
        .unwrap();
    let mut buf: Vec<u8> = Vec::with_capacity(buf_size);

    let dc: HDC = unsafe { GetDC(None) };
    if dc.is_invalid() {
        return Err(WinError::empty())
    }

    let _bitmap_info = BITMAPINFOHEADER {
        biSize: biheader_size_u32,
        biWidth: bitmap.bmWidth,
        biHeight: -bitmap.bmHeight.abs(),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: 0,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };

    let mut bmp: Vec<u8> =vec![0; buf_size]; 
    let _mr_right = unsafe { GetBitmapBits(
        icon_info.hbmColor,  
        buf_size as i32, 
        bmp.as_mut_ptr() as _, 
    )};
    unsafe { buf.set_len(bmp.capacity()) };
    let result = unsafe { ReleaseDC(None, dc) };
    
    if result != 1 {
        return Err(WinError::empty());
    }

    for chunk in bmp.chunks_exact_mut(4) {
        let [b, _, r, _] = chunk else { unreachable!() };
        mem::swap(b, r);
    }

    unsafe { DestroyIcon(hicon) }?;

    Ok(RgbaImage::from_vec(width_u32, height_u32, bmp).unwrap())
}