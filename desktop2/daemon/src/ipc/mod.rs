


mod ipc_conn;

use std::io::{Result as IoResult};
use std::future::Future;
use std::pin::{Pin, pin};
use std::task::{Context, Poll};

use derive_more::{Unwrap};

use futures::stream::{Stream, unfold};

use interprocess::local_socket::tokio::{Listener as TokioListener};
use interprocess::local_socket::traits::tokio::Listener as TokioListenerTrait;
use interprocess::local_socket::{GenericNamespaced, ListenerOptions, ToNsName};

use serde::{Deserialize, Serialize};

use crate::APP_NAME;
use crate::group::{Group, GroupId};

use self::ipc_conn::{IPCConn, ClientRole};

pub struct Requester(IPCConn);

impl Requester {
    pub async fn new() -> IoResult<Self> {
        IPCConn::connect(ClientRole::Requester).await.map(Self)
    }

    pub async fn request(&mut self, request: &Request) -> IoResult<Response> {
        self.0.send(request).await?;
        self.0.recv().await
    }
}

pub struct Subscriber(IPCConn);

impl Subscriber {
    pub async fn subscribe() -> IoResult<Self> {
        IPCConn::connect(ClientRole::Subscriber).await.map(Self)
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
    GUISubscription(Notifier),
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

    pub(crate) async fn accept(&mut self) -> IoResult<UnidentifiedConn> {
        let raw_conn = self.0.accept().await?;
        let conn = IPCConn::from_conn(raw_conn);
        Ok(UnidentifiedConn(conn))
    }

    #[must_use]
    pub(crate) async fn recv(&mut self) -> IoResult<RecievedConn> {
        let conn = self.0.accept().await?;
        let mut conn = IPCConn::from_conn(conn);
        
        let client_role = conn.recv::<ClientRole>().await?;

        let recieved_conn = match client_role {
            ClientRole::Requester => RecievedConn::Request(Responder(conn)),
            ClientRole::Subscriber => RecievedConn::GUISubscription(Notifier(conn)),
        };

        Ok(recieved_conn)
    }
}

pub(crate) struct UnidentifiedConn(IPCConn);

impl UnidentifiedConn {
    pub(crate) async fn recv_identification(self) -> IoResult<RecievedConn> {
        let mut conn = self.0;

        let client_role = conn.recv::<ClientRole>().await?;

        let recieved_conn = match client_role {
            ClientRole::Requester => RecievedConn::Request(Responder(conn)),
            ClientRole::Subscriber => RecievedConn::GUISubscription(Notifier(conn)),
        };

        Ok(recieved_conn)
    } 
}

#[derive(Debug, Deserialize, Serialize)]
pub enum Request {
    QueryCanUninstall,
    BlockGroup(Group),
    UnblockGroup(GroupId),
    QueryGroupInfo(GroupId),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum Response {
    QueryCanUninstall(bool),
    // Possible errors: GroupIdInUse
    BlockGroup(Result<(), RequestError>),
    // Possible errors: GroupNotFound, GroupIsLocked
    UnblockGroup(Result<Group, RequestError>),
    // Possible errors: GroupNotFound
    QueryGroupInfo(GroupInfo),
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub enum GroupInfo {
    NotBlocked,
    Blocked { is_locked: bool }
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

