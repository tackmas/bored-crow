
mod ipc_conn;

use std::io::{Result as IoResult};
use std::future::Future;
use std::pin::{Pin, pin};
use std::task::{Context, Poll};

use futures::stream::{Stream, unfold};

use interprocess::local_socket::tokio::{Listener as TokioListener};
use interprocess::local_socket::traits::tokio::Listener as TokioListenerTrait;
use interprocess::local_socket::{GenericNamespaced, ListenerOptions, ToNsName};

use serde::{Deserialize, Serialize};


use crate::APP_NAME;

use self::ipc_conn::{IPCConn, Lines, SendType};

pub use super::group::{Group, GroupConfig};
pub use super::group::block_config::{
    BlockRuleKind, CustomWeek, LockConfig, LockWhenBlocked, MoreLockConfig,
    Timer, TimeRange, TimeRangesOnWeek, UniformWeekdays, WeekSchedule
};
pub use super::group::id::{AsId, GroupId};

pub struct Requester(IPCConn);

impl Requester {
    pub async fn new() -> IoResult<Self> {
        IPCConn::connect(SendType::Request).await.map(Self)
    }

    pub async fn request(&mut self, request: &Request) -> IoResult<Response> {
        self.0.send(request).await?;
        self.0.recv().await
    }
}

pub struct Subscriber(IPCConn);

impl Subscriber {
    pub async fn subscribe() -> IoResult<Self> {
        IPCConn::connect(SendType::Subscribe).await.map(Self)
    }
    pub async fn recv_notification(&mut self) -> IoResult<Notification> {
        self.0.recv().await
    }
}



pub(crate) struct Responder(IPCConn);

impl Responder {
    pub async fn recv_request(&mut self) -> IoResult<Request> {
        self.0.recv().await
    }

    pub async fn send_response(&mut self, response: &Response) -> IoResult<()> {
        self.0.send(response).await
    }
}

pub(crate) struct Notifier(IPCConn);

impl Notifier {
    pub async fn notify(&mut self, notification: &Notification) -> IoResult<()> {
        self.0.send(notification).await
    }
}

pub(crate) enum RecievedConn {
    Request(Responder),
    Subscription(Notifier),
}

pub(crate) struct Server(TokioListener);

impl Server {
    pub(crate) fn new() -> IoResult<Self> {
        let socket_name = APP_NAME.to_ns_name::<GenericNamespaced>()?;

        let listener = ListenerOptions::new()
            .name(socket_name)
            .create_tokio()?;

        Ok(Self(listener))
    }

    #[must_use]
    pub(crate) async fn recv(&mut self) -> IoResult<RecievedConn> {
        let conn = self.0.accept().await?;
        let mut conn = IPCConn::from_conn(conn);
        
        let send_type = conn.recv::<SendType>().await?;

        let recieved_conn = match send_type {
            SendType::Request => RecievedConn::Request(Responder(conn)),
            SendType::Subscribe => RecievedConn::Subscription(Notifier(conn)),
        };

        Ok(recieved_conn)
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub enum Request {
    QueryCanUninstall,
    BlockGroup(Group),
    UnblockGroup(GroupId),
    QueryIsGroupLocked(GroupId),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum Response {
    QueryCanUninstall(bool),
    // Possible errors: GroupIdInUse
    BlockGroup(Result<(), RequestError>),
    // Possible errors: GroupNotFound, GroupIsLocked
    UnblockGroup(Result<Group, RequestError>),
    // Possible errors: GroupNotFound
    QueryIsGroupLocked(Result<(GroupId, bool), RequestError>),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum RequestError {
    GroupNotFound(GroupId),
    GroupIdInUse(GroupId),
    GroupIsLocked(GroupId)
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum Notification {
    GroupBlockFinished(Group),
}

