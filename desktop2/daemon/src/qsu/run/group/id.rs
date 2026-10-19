use std::fmt::Display;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};

use uuid::{Uuid};

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug)]
pub enum Error {
    UninitID,
}

pub trait AsId {
    fn as_id(&self) -> GroupId;
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct GroupId(Uuid);

impl GroupId {
    pub(super) fn new_unique_id() -> Self {
        let uuid = Uuid::new_v4();

        GroupId(uuid)
    }
}

impl Display for GroupId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl AsId for GroupId {
    fn as_id(&self) -> GroupId {
        *self
    }
}
