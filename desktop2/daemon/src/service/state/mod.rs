
mod group_unblockers;

// Std
use std::io::{Error as IoError, ErrorKind, Result as IoResult};
use std::borrow::{Cow};
use std::path::Path;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{Ordering};

// External
use futures::future::{select_all};

use interprocess::local_socket::tokio::Listener;

use futures::StreamExt;
use futures::stream::{FuturesUnordered};

use serde::{Deserialize, Serialize};

use tracing::{debug, error, info, warn};


use tokio::sync::mpsc;
use tokio::task::LocalSet;

// Local
use crate::{APP_NAME, unwrap_variant};
use crate::block_config::{PROHIBIT_UNINSTALL_COUNT};
use crate::ipc::{
    GroupInfo, Notification, Notifier, RecievedConn, Request, 
    RequestError, Response, Responder, Server, UnidentifiedConn,
};
use crate::group::{Group, Error as GroupError};
use crate::killer::{Killer};
use crate::saved::{Disk};

use self::group_unblockers::{GroupUnblockers};

use super::Shutdown;

pub(super) struct State {
    group_unblockers: GroupUnblockers,
    uninstall_tx: mpsc::Sender<Shutdown>,
    responders: Vec<Responder>,
    notifier: Option<Notifier>
}

impl State {
    pub(super) async fn load(uninstall_tx: mpsc::Sender<Shutdown>) -> Self {
        Self { 
            group_unblockers: load_and_block_groups().await,
            uninstall_tx,
            responders: Vec::new(),
            notifier: None
        }
    }
    pub(super) async fn run(&mut self) {
        //std::thread::spawn(run_time_change_watcher);
        let local_set = LocalSet::new();

        local_set.run_until(async {
            tokio::task::spawn_local(async {
                // service_deletion_event_listener().await;
            });   

            self.run_server().await;
        }).await;
    }

    async fn run_server(&mut self) {
        Killer::init().await;

        let mut server = Server::new()
            .expect("Failed to create Server instance; another instance may already be running");

        let mut pending_identifications = FuturesUnordered::new();

        loop {
            tokio::select! {
                unidentified_conn = server.accept() => {
                    if let Some(pending_identification) = pend_identification(unidentified_conn) {
                        pending_identifications.push(pending_identification);
                    }
                }

                Some(recieved_conn) = pending_identifications.next() => {
                    self.register_conn(recieved_conn);
                }

                (request, responder_i) = select_all_responders(&mut self.responders), 
                if !self.responders.is_empty() => self.handle_request(request, responder_i).await,
            
                group = self.group_unblockers.select_all(), 
                if !self.group_unblockers.is_empty() => self.on_group_block_finished(group).await,
            }
        }
    }
    
    fn register_conn(&mut self, recieved_conn: IoResult<RecievedConn>) {
        let recieved_conn = match recieved_conn {
            Ok(r) => r,
            Err(err) => {
                info!(%err, "Error recieving conn");
                return;
            }
        };

        match recieved_conn {
            RecievedConn::Request(responder) => self.responders.push(responder),
            RecievedConn::GUISubscription(notifier) => {
                debug!(subscription_already_present = self.notifier.is_some(), "Receiving GUI subscription");

                self.notifier = Some(notifier)
            } 
        }   
    } 

    async fn handle_request(&mut self, request: IoResult<Request>, responder_i: usize) {
        if let Err(_) = self.try_handle_request(request, responder_i).await {
            self.responders.swap_remove(responder_i);
        }
    }

    async fn try_handle_request(&mut self, request: IoResult<Request>, responder_i: usize) -> IoResult<()> {
        let request = request.inspect_err(|err| warn!(?err, "Error recieving request"))?;

        let response = match request {
            Request::QueryCanUninstall => {
                let can_uninstall = self.group_unblockers.is_empty();

                Response::QueryCanUninstall(can_uninstall)
            },
            Request::BlockGroup(group) => {
                let group_id = group.id;
                
                let res = self.group_unblockers
                    .block(group)
                    .await
                    .map_err(|_| RequestError::GroupIdInUse(group_id));

                Response::BlockGroup(res)
            },
            Request::QueryGroupInfo(group_id) => {
                let group_info = match self.group_unblockers
                    .is_group_locked(group_id)
                {
                    Ok(is_locked) => GroupInfo::Blocked { is_locked },
                    Err(_) => GroupInfo::NotBlocked
                };

                Response::QueryGroupInfo(group_info)
            },
            Request::UnblockGroup(group_id) => {
                let res = self.group_unblockers
                    .unblock(group_id)
                    .await
                    .map_err(|group_error| {
                        match group_error {
                            GroupError::GroupNotFound => RequestError::GroupNotFound(group_id),
                            GroupError::GroupIsLocked => RequestError::GroupIsLocked(group_id),
                            other => unreachable!(
                                "unblock() is documented to return only GroupNotFound/GroupIsLocked, got {other:?}"
                            )
                        }
                    });

                Response::UnblockGroup(res)
            }
        } ;    
        self.responders[responder_i]
            .send_response(&response)
            .await
            .inspect_err(|err| warn!(?err, "Error sending response"))
    }


    // OK
    async fn on_group_block_finished(&mut self, group: Group) {
        let Some(notifier) = &mut self.notifier else {
            return;
        };

        let res = try_notify_group_block_finished(notifier, group).await;

        if res.is_err() {
            self.notifier = None;
        }
    }
}

fn pend_identification(unidentified_conn: IoResult<UnidentifiedConn>) -> Option<impl Future<Output = IoResult<RecievedConn>>> {
    match unidentified_conn {
        Ok(u) => Some(u.recv_identification()),
        Err(err) => {
            info!(%err, "Error accepting conn");
            None
        }
    }
}

// ERROR HANDLING OK. TODO Box::pin regarding performance? 
async fn select_all_responders(responders: &mut [Responder]) -> (IoResult<Request>, usize) {
    let recv_request_iter = responders
        .iter_mut()
        .map(|responder| Box::pin(
            responder.recv_request()
        ));

    let (request_res, responder_i, _) = select_all(recv_request_iter).await;

    (request_res, responder_i)
}

// OK
async fn try_notify_group_block_finished(notifier: &mut Notifier, group: Group) -> Result<(), Group> {
    let notification = Notification::GroupBlockFinished(group);

    let Err(io_error) = notifier.notify(&notification).await else {
        return Ok(());
    };

    if is_client_disconnected(&io_error) {
        debug!("Subscriber disconnected before GroupBlockFinished could be delivered");
    } else {
        error!(
            error = ?io_error,
            "Failed to deliver GroupBlockFinished notification to subscriber"
        );
    }
    let group = unwrap_variant!(notification, Notification::GroupBlockFinished(a) => a);    

    Err(group)
}

// OK
async fn load_and_block_groups() -> GroupUnblockers {
    let saved = match SavedState::load().await {
        Ok(saved) => saved,
        Err(_err) => return GroupUnblockers::new()
    };

    let mut group_unblockers = GroupUnblockers::with_capacity(saved.groups.len());

    group_unblockers
        .block_all(saved.groups)
        .await
        .expect("All groups' id are unique since it is checked when recieving a new group from GUI");

    group_unblockers
}

fn is_client_disconnected(error: &IoError) -> bool {
    use std::io::ErrorKind::*;

    matches!(
        error.kind(),
        BrokenPipe | ConnectionReset | ConnectionAborted | NotConnected | UnexpectedEof
    )
}

#[derive(Deserialize, Serialize)]
struct SavedState {
    groups: Vec<Group>
}

impl Disk for SavedState {
    const RELATIVE_PATH: &str = "daemon.json";
}


pub fn can_uninstall() -> bool {
    let flag = PROHIBIT_UNINSTALL_COUNT.load(Ordering::SeqCst) == 0;

    println!("Can uninstall is {flag}");

    flag
}




/*
impl Serde for State {
    type Saved<'a> = SavedState<'a>;
    
    async fn from_saved(saved: Self::Saved<'static>) -> Self {
        let groups_iter = saved.groups
            .into_iter()
            .map(|saved_group| Group::from_saved(saved_group));

        let groups = {
            let groups_iter = saved.groups
                .into_iter()
                .map(|saved_group| Group::from_saved(saved_group));

            future::join_all(groups_iter).await
        };

        Self {
            groups,
        }
    }
    async fn to_saved(&self) -> Self::Saved<'_> {
        let saved_groups = {
            let saved_groups_iter = self.groups
                .iter()
                .map(|group| group.to_saved());

            future::join_all(saved_groups_iter).await
        };

        Self::Saved {
            groups: Cow::Owned(saved_groups)
        }
    }
}


*/









































