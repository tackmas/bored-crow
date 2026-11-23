use std::borrow::{Borrow};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, ErrorKind, Write};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};



use tracing::{error};

use utils::anyhow_ext::{self, ContextExt};


use super::{App2, Cache};
use super::itoa::{Buffer};
use super::platform;

const APPS_CACHE_FILE_NAME: &str = "apps.txt";
const APPS_CACHE_TEMP_FILE_NAME: &str = "apps_temp.txt";

pub fn cache_apps<'a, A: Borrow<App2>, K: AsRef<Path>>(apps_with_keys: impl IntoIterator<Item = (A, K)>) -> anyhow_ext::Result<()> {

    let file_path = apps_cache_file_path();
    
    super::create_dir_all(&file_path)?;

    let temp_file_path = apps_cache_temp_file_path();

    let temp_file = super::create_temp_file(&temp_file_path)?;

    super::try_lock(&temp_file, &temp_file_path)?;

    let mut temp_file = BufWriter::new(temp_file);

    match File::open(&file_path) {
        Ok(mut file) => {
            io::copy(&mut file, &mut temp_file)
                .with_ctx(|| 
                    format!(
                        "Failed to copy the content of {} to {}",
                        file_path.display(), temp_file_path.display()
                    )
                )?;
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(err).with_ctx(|| format!("Failed to open file {}", file_path.display())),
    }


    for (app, key) in apps_with_keys.into_iter() {
        let mut key = super::process_key(key)?
            .into_bytes();

        key.push(b'"');
        let app = app.borrow();

        cfg_select! {
            windows => platform::append_os_str_as_bytes(app.exe.as_os_str(), &mut key),
        }
        key.push(b'"');

        key.extend_from_slice(app.name.as_bytes());
        key.push(b'\n');

        temp_file.write_all(&key)
            .with_ctx(|| format!("Failed to write all bytes to {}", temp_file_path.display()))?;
    }

    super::flush_and_sync_temp_file(temp_file, &temp_file_path)?;

    super::rename_temp_file_to_file(&temp_file_path, &file_path)?;

    Ok(())
}


pub fn get_cached_app(key: impl AsRef<Path>) -> anyhow_ext::Result<Cache<App2>> {
    let path = apps_cache_file_path();

    let mut buffered_file = {
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Cache::NoHit),
            Err(err) => return Err(err).with_ctx(|| format!("Failed to open file {}", path.display()))
        };
            
        let capacity = file.metadata()
            .with_ctx(|| format!("Failed to read metadata of {}", path.display()))?
            .len() 
            + 100;

        BufReader::with_capacity(capacity as usize, file)
    };

    let key = super::process_key(key)?;
    let key_bytes = key.as_bytes();
    let len = key_bytes.len();
    let mut buf = Vec::with_capacity(100);

    loop {
        let bytes_read = buffered_file
            .read_until(b'\n', &mut buf)
            .with_ctx(|| format!("Failed to read bytes into buffer, from {}", path.display()))?;

        if bytes_read == 0 {
            break;
        }

        if buf.get(..len) == Some(key_bytes) {
            let app = app_from_cache_file_line(&buf[len..])?;

            return Ok(Cache::Hit(app))
        }

        buf.clear();
    }

    Ok(Cache::NoHit)
}

fn app_from_cache_file_line(bytes: &[u8]) -> anyhow_ext::Result<App2> {
    let start_quote_i = position_unescaped_quote(bytes)
        .ok_or("No starting quote for exe found")?;
    let end_quote_i = position_unescaped_quote(&bytes[start_quote_i + 1..])
        .ok_or("No ending quote for exe found")?
        + start_quote_i + 1;

    let exe_bytes = &bytes[start_quote_i + 1..end_quote_i];
    
    let (exe_as_double_bytes, _) = exe_bytes.as_chunks();
    let exe: Vec<_> = exe_as_double_bytes
        .iter()
        .map(|&double_byte| u16::from_le_bytes(double_byte))
        .collect();

    let exe = PathBuf::from(OsString::from_wide(&exe)).into();

    let name = String::from_utf8(bytes[end_quote_i + 1..].to_vec())
        .with_ctx(|| "App name in cache is not UTF-8")?
        .into();

    let app = App2::from(name, exe);

    Ok(app)
}

fn position_unescaped_quote(bytes: &[u8]) -> Option<usize> {
    let mut escaped = false;

    for (i, &b) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
        } else if b == b'\\' {
            escaped = true;
        } else if b == b'"' {
            return Some(i);
        }
    }
    None
}


fn apps_cache_file_path() -> PathBuf {
    let mut path = super::cache_dir();
    path.push(APPS_CACHE_FILE_NAME);

    path    
}

fn apps_cache_temp_file_path() -> PathBuf {
    let mut path = super::cache_dir();
    path.push(APPS_CACHE_TEMP_FILE_NAME);

    path
} 