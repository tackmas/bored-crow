use std::sync::atomic::{AtomicUsize};

use serde::{Deserialize, Serialize};

use uuid::{Uuid};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct GroupId(Uuid);

impl GroupId {
    pub fn new_unique_id() -> Self {
        let uuid = Uuid::new_v4();

        GroupId(uuid)
    }
}
