
pub mod apps;
pub mod images;
mod itoa;


use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc};
use std::time::{SystemTime};


use tracing::{error};

use utils::anyhow_ext::{self, ContextExt};

use xxhash_rust::xxh3;

use self::itoa::Buffer;

use super::{App2, image_to_handle};
use super::platform;






fn create_temp_file(temp_file_path: &Path) -> anyhow_ext::Result<File> {
    File::options()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&temp_file_path)
        .with_ctx(|| format!("Failed to create temp file {}", temp_file_path.display()))
}



pub fn process_key(key: impl AsRef<Path>) -> anyhow_ext::Result<String> {
    let mtime_since_unix_epoch_secs = mtime_since_unix_epoch_secs(&key)?;
    let hashed = hash_key(&key);
    let mut buffer = Buffer::new();
    Ok(buffer.format(hashed, mtime_since_unix_epoch_secs).to_string())
}


fn mtime_since_unix_epoch_secs(file_path: impl AsRef<Path>) -> anyhow_ext::Result<u64> {
    let file_path = file_path.as_ref();

    let secs = fs::metadata(file_path)
        .with_ctx(|| format!("Failed to read metadata of {}", file_path.display()))?
        .modified()
        .with_ctx(|| format!("Failed to read mtime of {}", file_path.display()))?
        .duration_since(SystemTime::UNIX_EPOCH)
        .with_ctx(|| format!("`mtime` of {} is before the Unix epoch", file_path.display()))?
        .as_secs();

    Ok(secs)
}
fn hash_key(key: impl AsRef<Path>) -> u64 {
    let mut buf = [0; 500];
    let mut len = 0;

    cfg_select! {
        windows => {
            use std::os::windows::ffi::{OsStrExt};
            key
                .as_ref()
                .as_os_str()
                .encode_wide() 
                .flat_map(|wide| wide.to_le_bytes())
                .enumerate()
                .for_each(|(i, byte)| {
                    buf[i] = byte;
                    len += 1;
                });

        }
    }

    let path_as_bytes = &buf[..len];

    xxh3::xxh3_64(path_as_bytes)
}

fn create_dir_all(file_path: impl AsRef<Path>) -> anyhow_ext::Result<()> {
    let app_cache_dir = file_path
        .as_ref()
        .parent()
        .expect("File path has a parent");

    fs::create_dir_all(app_cache_dir)
        .with_ctx(|| format!(
            "Failed to recursively create directories {}",
            app_cache_dir.display(),
        ))
}

fn cache_dir() -> PathBuf {
    daemon::saved::abs_file_path("cache")
}

fn try_lock(temp_file: &File, temp_file_path: impl AsRef<Path>) -> anyhow_ext::Result<()> {
    temp_file
        .try_lock()
        .with_ctx(|| format!("Failed to lock temp file {}", temp_file_path.as_ref().display()))
}

fn flush_and_sync_temp_file(temp_file: BufWriter<File>, temp_file_path: impl AsRef<Path>) -> anyhow_ext::Result<()> {
    let temp_file_path = temp_file_path.as_ref();
    
    temp_file
        .into_inner()
        .with_ctx(|| format!("Failed to flush buffered writes to temp file {}", temp_file_path.display()))?
        .sync_all()
        .with_ctx(|| format!("Failed to sync temp file {}", temp_file_path.display()))
}

fn rename_temp_file_to_file(temp_file_path: impl AsRef<Path>, file_path: impl AsRef<Path>) -> anyhow_ext::Result<()> {
    let temp_file_path = temp_file_path.as_ref();
    let file_path = file_path.as_ref();

    fs::rename(temp_file_path, file_path)
        .with_ctx(|| {
            let temp_file_name = temp_file_path
                .file_name()
                .expect("Always has a filename")
                .display();
            let file_name = file_path
                .file_name()
                .expect("Always has a file name")
                .display();
            format!("Failed to rename temp file {} to file {}", temp_file_name, file_name)
        })
}

#[derive(Clone, Copy, Debug)]
pub enum Cache<T> {
    Hit(T),
    NoHit
}

impl<T> Cache<T> {
    fn from_io_error(err: io::Error) -> io::Result<Self> {
        match err.kind() {
            ErrorKind::NotFound => Ok(Self::NoHit),
            _ => Err(err)
        }
    }
}