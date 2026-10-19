pub mod block_config;
pub mod id;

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


use self::block_config::{BlockRuleKind};
use self::block_config::killer::Targetable;
use self::id::{AsId, GroupId};

struct GroupUnblocker {
    id: GroupId,
    is_locked: Arc<AtomicBool>,
    unblocker_tx: oneshot::Sender<()>,
    join_handle: JoinHandle<Group>
}

impl GroupUnblocker {
    fn from_parts(
        id: GroupId,
        is_locked: Arc<AtomicBool>, 
        unblocker_tx: oneshot::Sender<()>, 
        join_handle: JoinHandle<Group>
    ) -> Self 
    {
        Self {
            id,
            is_locked,
            unblocker_tx,
            join_handle
        }
    }
    fn id(&self) -> GroupId {
        self.id
    }
    fn is_locked(&self) -> bool {
        self.is_locked.load(Ordering::SeqCst)
    }

    // This will never complete if the blocked group is blocked with a variant other than
    // BlockRuleKind::Timer(...)
    async fn await_block_finished(&mut self) -> Group {
        (&mut self.join_handle).await.unwrap()
    }

    // Returns Err(Self) if and only the group is locked
    async fn unblock(self) -> Result<Group, Self> {
        if self.is_locked() {
            return Err(self)
        }

        self.unblocker_tx.send(()).unwrap();

        let saved_group = self.join_handle.await.unwrap();

        Ok(saved_group)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Group {
    id: GroupId,
    config: GroupConfig
}

impl Group {
    async fn block(self) -> GroupUnblocker {
        let is_locked = Arc::new(AtomicBool::new(false));
        let (unblocker_tx, unblocker_rx) = oneshot::channel();
        let id = self.id;

        let join_handle = {
            let is_locked = is_locked.clone();

            task::spawn(async move {
                self.config.block_inner(is_locked, unblocker_rx).await;

                self
            })
        };

        GroupUnblocker::from_parts(id, is_locked, unblocker_tx, join_handle)
    }

    pub fn id(&self) -> GroupId {
        self.id
    }

    pub fn into_config(self) -> GroupConfig {
        self.config
    }
}

pub(crate) struct AllGroupUnblockers(Vec<GroupUnblocker>);

impl AllGroupUnblockers {
    pub fn new() -> Self {
        Self(Vec::new())
    }
    pub fn with_capacity(capacity: usize) -> Self {
        Self(Vec::with_capacity(capacity))
    }
    pub async fn block(&mut self, group: Group) -> Result<(), Error> {
        self.0
            .iter()
            .find(|group_unblocker| group_unblocker.id() == group.id())
            .is_none()
            .ok_or(Error::GroupIdInUse)?;

        let group_unblocker = group.block().await;

        self.0.push(group_unblocker);

        Ok(())
    } 
    pub async fn block_all(&mut self, groups: impl IntoIterator<Item = Group>) -> Result<(), Error> {
        for group in groups.into_iter() { 
            self.block(group).await?;
        }

        Ok(())
    }
    pub async fn unblock(&mut self, group_id: GroupId) -> Result<Group, Error> {
        let group_unblocker_i = self.0
            .iter()
            .position(|group_unblocker| group_unblocker.id == group_id)
            .ok_or(Error::GroupNotFound)?;

        self.0
            .remove(group_unblocker_i)
            .unblock()
            .await
            .map_err(|group_unblocker| {
                self.0.push(group_unblocker);
                Error::GroupIsLocked
            })
    }
    // Panics if self is empty
    pub async fn select_all(&mut self) -> Group {
        let group_unblockers_iter = self.0
            .iter_mut()
            .map(|group_unblocker| Box::pin(
                group_unblocker.await_block_finished()
            ));

        let (group, group_unblocker_i, _) = select_all(group_unblockers_iter).await;

        self.0.remove(group_unblocker_i);

        group
    }    
    pub async fn is_group_locked(&self, group_id: GroupId) -> Result<bool, Error> {
        let group_unblocker = self.0
            .iter()
            .find(|group_unblocker| group_unblocker.id == group_id)
            .ok_or(Error::GroupNotFound)?;

        Ok(group_unblocker.is_locked())
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<GroupConfig> for Group {
    fn from(group_config: GroupConfig) -> Self {
        Self {
            id: GroupId::new_unique_id(),
            config: group_config
        }
    }
}


#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct GroupConfig {
    pub targetable: Targetable,
    pub block_rule_kind: BlockRuleKind,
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