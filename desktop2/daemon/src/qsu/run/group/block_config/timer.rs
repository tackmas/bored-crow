use std::path::{PathBuf, Path};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{DateTime, Local};

use serde::{Deserialize, Serialize};

use tokio::sync::oneshot;
use tokio::task;
use tokio::time::{self, Duration};

use super::killer::{Killer, Targetable};

use super::{Group, LockWhenBlocked, MoreLockConfig};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Timer {
    date_time: DateTime<Local>,
    duration: Duration,
}

impl Timer {
    pub fn zero() -> Self {
        Self {
            date_time: Local::now(),
            duration: Duration::ZERO,
        }
    }
    pub fn duration(&self) -> &Duration {
        &self.duration
    }
    pub fn new(duration: Duration) -> Self {
        Self {
            date_time: Local::now(),
            duration,
        }
    }
    pub fn when_done(&self) -> DateTime<Local> {
        self.date_time + self.duration
    }

    pub(super) async fn block_group(
        &self,
        targetable: &Targetable,
        is_locked: &AtomicBool,
        lock_when_blocked: LockWhenBlocked,
    ) {
        let now = Local::now();

        let diff = self.when_done() - now;

        if diff.num_seconds() > 0 {
            if let Some(more_lock_config) = lock_when_blocked.flag {
                is_locked.store(true, Ordering::SeqCst);
                more_lock_config.enable();
            }

            Killer::target(targetable.clone(), false).await;

            let diff_std = diff
                .to_std()
                .expect("if statement gurantees positive duration");

            println!("{diff_std:?}");


            time::sleep(diff_std).await;

            if let Some(more_lock_config) = lock_when_blocked.flag {
                is_locked.store(false, Ordering::SeqCst);
                more_lock_config.disable();
            } 

            Killer::untarget(targetable.clone(), false).await;

        }
    }

    pub(super) async fn lock_timer(
        &self, 
        is_locked: &AtomicBool, 
        more_lock_config: MoreLockConfig,
    )
    {
        let now = Local::now();

        let diff = self.when_done() - now;

        if diff.num_seconds() > 0 {
            is_locked.store(true, Ordering::SeqCst);
            more_lock_config.enable();

            println!("Locking");

            let diff_std = diff
                .to_std()
                .expect("if statement gurantees positive duration");

            time::sleep(diff_std).await;

            println!("Lock Timer completed");

            is_locked.store(false, Ordering::SeqCst);
            more_lock_config.disable();
        }
    }    
}

