pub mod killer;
pub mod timer;
pub mod time_range;

use std::path::Path;
use std::pin::pin;
use std::sync::{Arc};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use futures::future::{select};

use serde::{Deserialize, Serialize};

use tokio::sync::oneshot;
use tokio::task::{self, JoinHandle};

use super::{Group, GroupConfig};
use super::id::{AsId, GroupId};

use self::killer::{Killer};
pub use self::timer::Timer;
pub use self::time_range::{CustomWeek, TimeRange, TimeRangesOnWeek, UniformWeekdays, WeekSchedule};

pub static PROHIBIT_UNINSTALL_COUNT: AtomicUsize = AtomicUsize::new(0);

fn increase_prohibit_uninstall_count() {
    let old = PROHIBIT_UNINSTALL_COUNT.fetch_add(1, Ordering::SeqCst);
    println!("Increased prohibit uninstall count. New value: {}", old + 1)
}

fn decrease_prohibit_uninstall_count() {
    let old = PROHIBIT_UNINSTALL_COUNT.fetch_sub(1, Ordering::SeqCst);
    println!("Decreased prohibit uninstall count. New value: {}", old - 1)
}


#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum BlockRuleKind {
    // Timer
    Timer(Timer, LockWhenBlocked),
    // Time range
    CustomWeekSchedule(WeekSchedule<CustomWeek>, LockConfig),
    UniformWeekSchedule(WeekSchedule<UniformWeekdays>, LockConfig)
}

impl GroupConfig {
    pub(super) async fn block_inner(&self, is_locked: Arc<AtomicBool>, unblocker_rx: oneshot::Receiver<()>) {
        match &self.block_rule_kind {
            BlockRuleKind::Timer(timer, lock_when_blocked) => { 
                let block = pin!(
                    timer.block_group(&self.targetable, &is_locked, *lock_when_blocked)
                );
                select(block, unblocker_rx).await;
                Killer::untarget(self.targetable.clone(), false).await;
            },
            BlockRuleKind::CustomWeekSchedule(custom_week_schedule, lock_config) => {
                let block = |lock_when_blocked| {
                    let custom_week_schedule = &custom_week_schedule;
                    let targetable = &self.targetable;
                    let is_locked = &is_locked;
                    async move {
                        custom_week_schedule
                            .block_with_time_range(targetable, is_locked, lock_when_blocked).await as ();
                    }
                };

                join(lock_config, &is_locked, unblocker_rx, block).await;
                Killer::untarget(self.targetable.clone(), false).await;
            }
            BlockRuleKind::UniformWeekSchedule(uniform_week_schedule, lock_config) => {
                let block = |lock_when_blocked| {
                    let uniform_week_schedule = &uniform_week_schedule;
                    let targetable = &self.targetable;
                    let is_locked = &is_locked;
                    async move {
                        uniform_week_schedule
                            .block_with_time_range(targetable, is_locked, lock_when_blocked).await as ();
                    }
                };
                join(lock_config, &is_locked, unblocker_rx, block).await;
                Killer::untarget(self.targetable.clone(), false).await;
            }
        };
    }
}

async fn join<Fut>(
    lock_config: &LockConfig,
    is_locked: &AtomicBool,
    unblocker_rx: oneshot::Receiver<()>, 
    f: impl Fn(LockWhenBlocked) -> Fut
)
where 
    Fut: Future<Output = ()> + Send + Sync
{
    match lock_config {
        LockConfig::NoLock => {
            let lock_when_blocked = None.into();
        
            tokio::select! {
                _ = unblocker_rx => {}
                _ = f(lock_when_blocked) => {}
            }        
        },
        LockConfig::LockWhenBlocked(more_lock_config) => {
            let lock_when_blocked = Some(*more_lock_config).into();
        
            tokio::select! {
                _ = unblocker_rx => {}
                _ = f(lock_when_blocked) => {}
            } 
 
        },
        LockConfig::Timer(timer, more_lock_config) => {
            let lock_when_blocked = None.into();
            let lock_config = timer.lock_timer(&is_locked, *more_lock_config);

            tokio::select! {
                (_, _) = async { tokio::join!(lock_config, unblocker_rx) } => {}
                _ = f(lock_when_blocked) => {}
            }
        }
    }
}


#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum LockConfig {
    NoLock,
    LockWhenBlocked(MoreLockConfig),
    Timer(Timer, MoreLockConfig),
} 

impl LockConfig {
    pub fn from_lock_when_blocked(lock_when_blocked: LockWhenBlocked) -> Self {
        match lock_when_blocked.flag {
            Some(more_lock_config) => LockConfig::LockWhenBlocked(more_lock_config),
            None => LockConfig::NoLock
        }

    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub struct MoreLockConfig {
    pub prohibit_uninstall: bool,
}

impl MoreLockConfig {
    pub fn enable(self) {
        let Self { prohibit_uninstall } = self;

        if prohibit_uninstall {
            increase_prohibit_uninstall_count();
        }

        println!("Enabled MoreLockConfig")
    }
    pub fn disable(self) {
        let Self { prohibit_uninstall } = self;

        if prohibit_uninstall {
            decrease_prohibit_uninstall_count();
        }
        println!("Disabled MoreLockConfig")
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct LockWhenBlocked {
    flag: Option<MoreLockConfig>
}

impl LockWhenBlocked {
    pub fn from_lock_config(lock_config: &LockConfig) -> Self {
        match lock_config {
            LockConfig::NoLock => LockWhenBlocked::from(None),
            LockConfig::LockWhenBlocked(more_lock_config) => {
                LockWhenBlocked::from(Some(*more_lock_config))
            },
            LockConfig::Timer(..) => {
                panic!("LockConfig cannot be LockConfig::Timer in this method")
            }
        }
    }
}

impl From<Option<MoreLockConfig>> for LockWhenBlocked {
    fn from(value: Option<MoreLockConfig>) -> Self {
        LockWhenBlocked { flag: value }
    }
}