
use std::fs::{self};
use std::io::{BufWriter, ErrorKind};
use std::path::{Path, PathBuf};

use iced::widget::image::{Handle};

use image::{ImageError, ImageFormat, ImageResult, RgbaImage};

use tracing::{error};

use utils::anyhow_ext::{self, ContextExt};

use super::{Cache};

const IMAGE_CACHE_FILE: bool = false;
const IMAGE_CACHE_TEMP_FILE: bool = true;




pub fn cache_image(
    image: &RgbaImage,
    key: impl AsRef<Path>
) -> anyhow_ext::Result<()> 
{
    let temp_file_path = image_cache_file_path(&key, IMAGE_CACHE_TEMP_FILE)?;
    let file_path = image_cache_file_path(&key, IMAGE_CACHE_FILE)?;

    if fs::exists(&file_path)
        .with_ctx(|| format!("Failed to check if {} exists", file_path.display()))?
    {
        return Ok(())
    }

    super::create_dir_all(&temp_file_path)?;

    let temp_file = super::create_temp_file(&temp_file_path)?;

    super::try_lock(&temp_file, &temp_file_path)?;

    let mut temp_file = BufWriter::new(temp_file);

    image
        .write_to(&mut temp_file, ImageFormat::Png)
        .with_ctx(|| format!("Failed to write image to temp file {}", temp_file_path.display()))?;

    super::flush_and_sync_temp_file(temp_file, &temp_file_path)?;


    super::rename_temp_file_to_file(&temp_file_path, &file_path)?;

    Ok(())
}

pub fn get_cached_image(key: impl AsRef<Path>) -> anyhow_ext::Result<Cache<Handle>> {
    let path = image_cache_file_path(key, IMAGE_CACHE_FILE)?;

    match image::open(&path) {
        Ok(dyn_image) => Ok(Cache::Hit(super::image_to_handle(dyn_image.into_rgba8()))),
        Err(ImageError::IoError(err)) if err.kind() == ErrorKind::NotFound => Ok(Cache::NoHit),
        Err(err) => Err(err).with_ctx(|| format!("Failed to open and read image {}", path.display()))
    }
}

fn image_cache_file_path(key: impl AsRef<Path>, temp_file: bool) -> anyhow_ext::Result<PathBuf> {
    let mut path = super::cache_dir();
    path.push("images");

    let mut key = super::process_key(key)?;
    
    if temp_file {
        key.push_str("_temp");
    }

    key.push_str(".png");

    path.push(key);

    Ok(path)
}