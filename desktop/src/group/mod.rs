pub mod block_config;
pub mod id;

use std::any::TypeId;
use std::borrow::Cow;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::oneshot;

use crate::impl_into_parts;

impl_into_parts!(
    IntoGroupParts, 
    SavedGroup, 
    id, Id, 
    exe_paths, Vec<Arc<Path>>, 
    websites, Vec<String>,
    block_config, Option<BlockRuleKind>
);

use crate::saved::{Group as SavedGroup};

pub use self::id::{AsId, Id};
pub use self::block_config::{
    BlockConfig, BlockRuleKind, CustomWeek, LockConfig, LockWhenBlocked, 
    MoreLockConfig, Timer, TimeRange, TimeRangesOnWeek, UniformWeekdays, 
    WeekSchedule, WeekScheduleT
};

pub struct Group {
    pub id: Id,
    pub exe_paths: Vec<Arc<Path>>,
    pub websites: Vec<String>,
    unblocker_tx: Mutex<Option<Unblocker>>,
    is_locked: AtomicBool,
}

impl Group {
    pub fn with(exe_paths: Vec<Arc<Path>>, websites: Vec<String>) -> Self {
        let id = Id::new_unique_id().unwrap();
        let unblocker_tx = Mutex::new(None);
        let is_locked = AtomicBool::new(false);

        Group {
            id,
            exe_paths,
            websites,
            unblocker_tx,
            is_locked,
        }
    }

    pub async fn from_saved(saved_group: impl IntoGroupParts) -> Arc<Self> {
        let (id, exe_paths, websites, block_rule_kind) = saved_group.into_parts();

        let block_config = block_rule_kind
            .map(|block_rule_kind| BlockConfig::from_saved(block_rule_kind, id));

        let group = Arc::new(Self {
            id,
            exe_paths,
            websites,
            unblocker_tx: Mutex::new(None),
            is_locked: AtomicBool::new(false),
        });

        if let Some(block_config) = block_config {
            let group = group.clone();
            group.block(block_config).await;
        }
        println!("Loaded Group (Id: {})", group.as_id());

        group
    }

    pub fn is_blocked(&self) -> bool {
        let is_blocked = self.unblocker_tx.lock().unwrap().is_some();

        println!("Is blocked: '{is_blocked}'");

        is_blocked
    }

    pub fn is_locked(&self) -> bool {
        self.is_locked.load(Ordering::Acquire)
    }

    pub async fn block(self: Arc<Self>, block_config: BlockConfig) {
        let (unblocker_tx, unblocker_rx) = oneshot::channel::<()>();
        {
            let mut guard = self.unblocker_tx.lock().unwrap();

            if guard.is_some() {
                eprintln!("Already blocked");

                return;
            }

            *guard = Some(Unblocker::new(unblocker_tx));

            println!("Set 'Unblocker' to 'Some'");           
        }

        println!("Blocking Group (Id: {})", self.as_id());

        block_config.kind.block_group(self, unblocker_rx).await;
    }
    pub fn unblock(&self) -> Result<(), &'static str> {
        let is_locked = self.is_locked();

        if is_locked {
            eprintln!("Group is locked");
            return Err("group is locked");
        }

        let Some(unblocker_tx) = self.take_unblocker() else {
            println!("Already is not blocked (Group::unblock)");

            return Ok(())
        };
        unblocker_tx.unblock();

        println!("Unblocked Group (Id: {})", self.as_id());

        Ok(())
    }

    // Forcibly unblocks the group, even if it is locked
    pub fn force_unblock(&self) {
        let Some(unblocker_tx) = self.take_unblocker() else {
            println!("Already is not blocked (Group::force_unblock)");
            return;
        };
        unblocker_tx.unblock();

        println!("Forcibly unblocked Group (Id: {})", self.as_id());
    }
    fn clear_unblocker(&self) {
        let _ = self.take_unblocker();

        println!("Cleared Unblocker in Group (Id: {})", self.as_id());
    }
    fn take_unblocker(&self) -> Option<Unblocker> {
        let unblocker = self.unblocker_tx.lock().unwrap().take();

        println!("Took Unblocker in Group (Id: {})", self.as_id());

        unblocker
    }
    fn lock(&self, more_lock_config: MoreLockConfig) {
        self.is_locked.store(true, Ordering::Release);

        more_lock_config.enable();

        println!("Locked Group (Id: {})", self.as_id());
    }
    fn unlock(&self, more_lock_config: MoreLockConfig) {
        self.is_locked.store(false, Ordering::Release);

        more_lock_config.disable();

        println!("Unlocked Group (Id: {})", self.as_id());
    }


}

impl AsId for Group {
    fn as_id(&self) -> Id {
        self.id
    }
}

pub struct Unblocker {
    unblock_tx: oneshot::Sender<()>,
}


impl Unblocker {
    fn new(unblock_tx: oneshot::Sender<()>) -> Self {
        Self { unblock_tx }
    }
    fn unblock(self) {
        self.unblock_tx.send(());
    }
}

