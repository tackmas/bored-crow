use std::sync::atomic::{AtomicUsize};

use serde::{Deserialize, Serialize};

use uuid::{Uuid};

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct GroupId(Uuid);

impl GroupId {
    pub(super) fn new_unique_id() -> Self {
        let uuid = Uuid::new_v4();

        GroupId(uuid)
    }
}
