

pub mod channel;
mod extension_conn;
mod extension_native_app_ipc;
mod run;

use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::sync::{Arc};

// use fastwebsockets::{Frame, Payload, Role, WebSocket};

use serde::{Deserialize, Serialize};

use crate::enum_visible_windows::{Exe};

pub use self::channel::{Killer};

macro_rules! unwrap_or_log_and_return {
    (Result, $res:expr, $log_context:literal) => {
        match $res {
            Ok(v) => v,
            Err(err) => {
                tracing::error!(error = %err, "{}", $log_context);
                return;
            }
        }
    };
    (Option, $opt:expr, $log_context:literal) => {
        match $opt {
            Some(v) => v,
            None => {
                tracing::error!("{}", $log_context);
                return;
            }
        }
    };
}


pub(crate) use unwrap_or_log_and_return;

macro_rules! unwrap_res_or_log_return {
    ($res:expr, $log:expr) => {
        match $res {
            Ok(v) => v,
            Err(err) => {
                $log(err);
                return;
            }
        }       
    };
}

pub(crate) use unwrap_res_or_log_return;


#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Targets {
    pub exes: Vec<Arc<Path>>,
    pub websites: Vec<Arc<str>>,
}
