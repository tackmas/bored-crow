
use std::sync::{Arc};
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::{oneshot};
use tokio::task::{JoinHandle};

use super::{Group, GroupId};


#[derive(Debug)]
pub struct GroupUnblocker {
    id: GroupId,
    is_locked: Arc<AtomicBool>,
    unblocker_tx: oneshot::Sender<()>,
    join_handle: JoinHandle<Group>
}

impl GroupUnblocker {
    pub fn from_parts(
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
    pub fn id(&self) -> GroupId {
        self.id
    }
    pub fn is_locked(&self) -> bool {
        self.is_locked.load(Ordering::SeqCst)
    }

    // This will never complete if the blocked group is blocked with a variant other than
    // BlockRuleKind::Timer(...)
    pub async fn await_block_finished(&mut self) -> Group {
        (&mut self.join_handle).await.unwrap()
    }

    // Returns Err(Self) if and only the group is locked
    pub async fn unblock(self) -> Result<Group, Self> {
        if self.is_locked() {
            return Err(self)
        }

        self.unblocker_tx.send(()).unwrap();

        let saved_group = self.join_handle.await.unwrap();

        Ok(saved_group)
    }
}
