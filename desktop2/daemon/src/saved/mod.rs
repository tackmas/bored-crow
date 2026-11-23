
use std::{thread};
use std::io::{Error as IOError, Result as IoResult, Write};
use std::ffi::{OsString};
use std::fs::{create_dir_all, File, read_to_string, rename, write};
use std::marker::{PhantomData};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, mpsc as sync_mpsc};
use std::sync::atomic::{AtomicBool, Ordering};
use directories::ProjectDirs;

use async_trait::async_trait;

use serde::{Deserialize, Serialize};
use serde::de::DeserializeOwned;
use serde_json::{Value};

use tokio::fs::{self as tokio_fs, create_dir_all as tokio_create_dir_all, read_to_string as tokio_read_to_string};
use tokio::sync::{oneshot};

use crate::{APP_NAME};

macro_rules! unwrap_or_reply {
    ($res:expr) => {
        
    };
}

/*

#[derive(Debug, Deserialize, Serialize)]
pub struct Saved {
    pub groups: Vec<Group>
}

*/
pub trait Disk: DeserializeOwned + Serialize {
    // Without the extension. For example with a file "yoyoyo.json", set FILE_NAME to "yoyoyo" 
    const RELATIVE_PATH: &str;

    async fn save(&self) -> Result<(), IOError> {
        let file_path = async_abs_file_path(Self::RELATIVE_PATH).await;

        let json = serde_json::to_string_pretty(self)?;
        tokio_fs::write(file_path, json).await
    }

    async fn load() -> Result<Self, IOError> {
        let file_path = async_abs_file_path(Self::RELATIVE_PATH).await;
        let json = tokio_read_to_string(&file_path).await?;

        serde_json::from_str(&json)
            .map_err(IOError::from)
    }
}

type SaveJob<T> = (T, oneshot::Sender<Result<(), IOError>>);

#[derive(Debug)]
pub struct SaveSender<T> {
    tx: sync_mpsc::Sender<SaveJob<T>>,
}

// We have to manually implement Clone since deriving Clone 
// places a implicit T: Clone bound, which is not necessary
impl<T> Clone for SaveSender<T> {
    fn clone(&self) -> Self {
        Self {
            tx: self.tx.clone()
        }
    }
}

impl<T: Disk + Send + 'static> SaveSender<T> {
    pub fn init_save_thread() -> Result<SaveSender<T>, &'static str> {
        static INIT_SAVE_THREAD_DONE: AtomicBool = AtomicBool::new(false);

        let (save_tx, save_rx) = sync_mpsc::channel::<SaveJob<T>>();

        let rel_path: &Path = <T as Disk>::RELATIVE_PATH.as_ref();
        let path_to_target_file = abs_file_path(rel_path);
        let rel_path_to_temp_file = rel_path_to_temp_file(rel_path)?;

        let path_to_temp_file = abs_file_path(&rel_path_to_temp_file);

        if INIT_SAVE_THREAD_DONE.swap(true, Ordering::SeqCst) {
            return Err("Already initialized")
        }
        

        thread::spawn(move || {

            for (to_save, reply_tx) in save_rx.iter() {
                let res = save_to_disk(&to_save, &path_to_temp_file, &path_to_target_file);

                reply_tx.send(res).expect("Reciever half awaits/recieves message");
            }
        });

        Ok(Self { tx: save_tx })        
    }
    pub fn save(&self, to_save: T) -> impl Future<Output = IoResult<()>> + use<T> {
        let (reply_tx, reply_rx) = oneshot::channel();

        self.tx
            .send((to_save, reply_tx))
            .expect("Reciever half is in a infinite loop recieving");

        async move {
            reply_rx.await.expect("Sender half always sends a value, or the thread it is in has panicked")
        }
    }
}

fn rel_path_to_temp_file(relative_path: &Path) -> Result<PathBuf, &'static str> {
    let rel_path_to_temp_file = 'yo: {
        let prefix = relative_path.file_prefix().ok_or("`RELATIVE_PATH` does not have a file name")?;
        const TEMP_SUFFIX_LEN: usize = "_temp".len();
        let len = relative_path.as_os_str().len() + TEMP_SUFFIX_LEN;
        let mut rel_path_to_temp_file = OsString::with_capacity(len);
        rel_path_to_temp_file.push(prefix);
        rel_path_to_temp_file.push("_temp");
        let Some(extension) = relative_path.extension() else {
            break 'yo rel_path_to_temp_file;
        };
        rel_path_to_temp_file.push(".");
        rel_path_to_temp_file.push(extension);
        rel_path_to_temp_file
    };

    Ok(PathBuf::from(rel_path_to_temp_file))
}

fn save_to_disk<T: Serialize>(to_save: &T, path_to_temp_file: &Path, path_to_target_file: &Path) -> IoResult<()> {
    let json = serde_json::to_string_pretty(to_save)?;
    let mut file = File::create(path_to_temp_file)?;
    file.write_all(json.as_bytes())?;
    file.sync_all()?;
    rename(path_to_temp_file, path_to_target_file)
}

fn load<T>(file_name: &Path) -> Result<T, IOError> 
where 
    T: DeserializeOwned
{
    let file_path = abs_file_path(file_name);
    let json = read_to_string(&file_path)?;

    serde_json::from_str(&json)
        .map_err(IOError::from)

    // Ok(Disk::from_saved(saved))

   // unimplemented!()
}

async fn async_load<'a, T>(file_name: &Path) -> Result<T, IOError> 
where 
    T: DeserializeOwned
{
    let file_path = async_abs_file_path(file_name).await;
    let json = tokio_read_to_string(&file_path).await?;

    serde_json::from_str(&json)
        .map_err(IOError::from)

    //let saved = serde_json::from_str::<<T as Disk>::Saved<'_>>(&json)?;

    //Ok(T::from_saved(saved).await)
}

async fn async_save<'a, T>(file_name: &Path, to_save: &T) 
where 
    T: Serialize
{
    let file_path = async_abs_file_path(file_name).await;

    // let saved = to_save.to_saved();
    let json = serde_json::to_string_pretty(to_save).unwrap();
    tokio::fs::write(file_path, json).await.unwrap();
}

pub fn abs_file_path(rel_path: impl AsRef<Path>) -> PathBuf {
    let proj_dirs =
        ProjectDirs::from("", "", APP_NAME).expect("could not determine directories");

    let data_local_dir = proj_dirs.data_local_dir();

    create_dir_all(data_local_dir).expect("Failed to create data dir");

    data_local_dir.join(rel_path)
}

async fn async_abs_file_path(rel_path: impl AsRef<Path>) -> PathBuf {
    let proj_dirs =
        ProjectDirs::from("", "", APP_NAME).expect("could not determine directories");
    
    let data_local_dir = proj_dirs.data_local_dir();

    tokio_create_dir_all(data_local_dir)
        .await
        .expect("Failed to create data dir");

    data_local_dir.join(rel_path)
}

/*

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Group {
    pub id: Id,
    pub name: String,
    pub exe_paths: Vec<Arc<Path>>,
    pub websites: Vec<String>,
    pub block_config: Option<BlockRuleKind>
}


*/

/*

pub trait Disk: Sized + Send + Serde + Sync {
    fn load(file_name: &Path) -> impl Future<Output = Result<Self, IOError>> + Send + Sync {
        async move {
            let file_path = async_file_path(file_name).await;
            let json = tokio_read_to_string(&file_path).await?;

            let saved: Self::Saved<'_> = serde_json::from_str(&json)?;

            Ok(Self::from_saved(saved).await)            
        }
    }

    fn save(&self, file_name: &Path) -> impl Future<Output = ()> + Send + Sync {
        async move {
            let file_path = async_file_path(file_name).await;

            let saved = self.to_saved();
            let json = serde_json::to_string_pretty(&saved).unwrap();
            tokio::fs::write(file_path, json).await.unwrap();            
        }
    }
}

pub trait Serde:
    Send
    + Sized
    + Sync
{
    type Saved<'a>: Clone + Deserialize<'a> + Send + Serialize + Sync;

    fn from_saved(saved: Self::Saved<'static>) -> impl Future<Output = Self> + Send + Sync;
    fn to_saved(&self) -> Self::Saved<'_>;  
}

pub trait Disk2: 
    DeserializeOwned 
    + Sized 
    + Serialize 
{
    const FILE_NAME: &str;

    fn save(&self) -> impl Future<Output = ()> {
        async move {
            let file_path = async_file_path(Self::FILE_NAME.as_ref()).await;

            let json = serde_json::to_string_pretty(self).unwrap();
            tokio::fs::write(file_path, json).await.unwrap();            
        }
    }
    fn load() -> impl Future<Output = Result<Self, IOError>> {
        async move {
            let file_path = async_file_path(Self::FILE_NAME.as_ref()).await;
            let json = tokio_read_to_string(&file_path).await?;

            serde_json::from_value(Value::String(json))
                .map_err(IOError::from)     
        }
    }
}

*/