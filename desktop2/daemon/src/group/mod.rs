
mod group_unblocker;
mod id;

use std::any::TypeId;
use std::borrow::Cow;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};

use futures::future::{SelectAll, select_all};

use serde::{Deserialize, Deserializer, Serialize};
use serde::de::DeserializeOwned;

use tokio::sync::oneshot;
use tokio::task::{self, JoinHandle};


use crate::block_config::{BlockRuleKind};
use crate::killer::Targets;

pub use self::group_unblocker::{GroupUnblocker};
pub use self::id::{GroupId};


#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Group {
    pub id: GroupId,
    pub targets: Targets,
    pub block_rule_kind: BlockRuleKind,
}

impl Group {
    pub(crate) async fn block(self) -> GroupUnblocker {
        let is_locked = Arc::new(AtomicBool::new(false));
        let (unblocker_tx, unblocker_rx) = oneshot::channel();
        let id = self.id;

        let join_handle = {
            let is_locked = is_locked.clone();

            task::spawn(async move {
                self.block_rule_kind.block(&self.targets, &is_locked, unblocker_rx).await;

                self
            })
        };

        GroupUnblocker::from_parts(id, is_locked, unblocker_tx, join_handle)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Error {
    GroupIdInUse,
    GroupNotFound,
    GroupIsLocked
}



/*
        let exe_paths: Vec<Arc<Path>> = saved.exe_paths
            .into_iter()
            .map(|exe_path| exe_path.into())
            .collect();

        let websites: Vec<String> = saved.websites
            .into_iter()
            .map(|exe_path| exe_path.into())
            .collect();

        let block_rule_kind = saved.block_rule_kind.clone();

        let group = Self {
            id,
            exe_paths,
            websites,
            unblocker_tx: Mutex::new(None),
            is_locked: AtomicBool::new(false),
        }; */


/*

impl<'de> Deserialize<'de> for Group<Idle> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>
    {
        Ok(Self {
            id: GroupId::deserialize(deserializer)?,
            exe_paths: Vec::deserialize(deserializer)?,
            websites: Vec::deserialize(deserializer)?,
            block_rule_kind: BlockRuleKind::deserialize(deserializer)?,
            unblocker_tx: Mutex::new(None),
            is_locked: AtomicBool::new(false),
            _state: PhantomData
        })
    }
}
*/

/*
impl Serde for Group {
    type Saved<'a> = SavedGroup<'a>;

    async fn from_saved(saved: Self::Saved<'static>) -> Self {
        let group = Self {
            id: saved.id,
            exe_paths: saved.exe_paths.into(),
            websites: saved.websites.into(),
            block_rule_kind: saved.block_rule_kind.into_owned(),
            unblocker_tx: Mutex::new(None),
            is_locked: AtomicBool::new(false),
        };


        todo!()
    }
    fn to_saved(&self) -> Self::Saved<'_> {
        Self::Saved {
            id: self.id,
            exe_paths: Cow::Borrowed(&self.exe_paths),
            websites: Cow::Borrowed(&self.websites),
            block_rule_kind: Cow::Borrowed(&self.block_rule_kind)
        }
    }
}

*/