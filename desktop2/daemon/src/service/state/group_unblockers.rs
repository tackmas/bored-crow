use std::collections::HashMap;

use futures::future;

use crate::group::{Error, Group, GroupId, GroupUnblocker};

pub(super) struct GroupUnblockers(HashMap<GroupId, GroupUnblocker>);

impl GroupUnblockers {
    pub fn new() -> Self {
        Self(HashMap::new())
    }
    pub fn with_capacity(capacity: usize) -> Self {
        Self(HashMap::with_capacity(capacity))
    }
    pub async fn block(&mut self, group: Group) -> Result<(), Error> {
        if self.0.contains_key(&group.id) {
            return Err(Error::GroupIdInUse);
        }

        let group_unblocker = group.block().await;

        self.0.insert(group_unblocker.id(), group_unblocker);

        Ok(())
    }
    pub async fn block_all(
        &mut self,
        groups: impl IntoIterator<Item = Group>,
    ) -> Result<(), Error> {
        for group in groups {
            self.block(group).await?;
        }

        Ok(())
    }
    pub async fn unblock(&mut self, group_id: GroupId) -> Result<Group, Error> {
        self.0
            .remove(&group_id)
            .ok_or(Error::GroupNotFound)?
            .unblock()
            .await
            .map_err(|group_unblocker| {
                self.0.insert(group_id, group_unblocker);
                Error::GroupIsLocked
            })
    }
    // Panics if self is empty
    pub async fn select_all(&mut self) -> Group {
        let futures = self.0
            .values_mut()
            .map(|group_unblocker| Box::pin(group_unblocker.await_block_finished()));

        let (group, _, _) = future::select_all(futures).await;

        self.0.remove(&group.id);

        group
    }
    pub fn is_group_locked(&self, group_id: GroupId) -> Result<bool, Error> {
        self.0
            .get(&group_id)
            .map(GroupUnblocker::is_locked)
            .ok_or(Error::GroupNotFound)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}