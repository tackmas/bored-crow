use std::path::{PathBuf};

use futures::{SinkExt};

use tokio::net::{TcpStream};

use tokio_tungstenite::{WebSocketStream};
use tokio_tungstenite::tungstenite::{Bytes, Error as TungsteniteError};
use tokio_tungstenite::tungstenite::protocol::{Message as Payload};

use crate::browser::{BrowserExe};

pub(super) struct ExtensionConn {
    pub ws_stream: WebSocketStream<TcpStream>,
    pub browser_exe: BrowserExe
}

impl ExtensionConn {
    pub(super) fn from(ws_stream: WebSocketStream<TcpStream>, browser_exe: BrowserExe) -> Self {
        Self {
            ws_stream,
            browser_exe
        }
    }
    pub(super) async fn send_msg(&mut self, msg: WebSocketMessage<'_>) -> Result<(), TungsteniteError> {
        let payload = Payload::Binary(Bytes::from_owner(msg.into_bytes()));
        self.ws_stream.send(payload).await
    }
}

#[derive(Clone, Copy)]
pub(super) enum WebSocketMessage<'a> {
    Target(&'a str),
    Untarget(&'a str)
}

impl<'a> WebSocketMessage<'a> {
    pub(super) fn into_bytes(self) -> Vec<u8> {
        const TARGET: u8 = 1;
        const UNTARGET: u8 = 0;

        let (tag, website) = match self {
            WebSocketMessage::Target(website) => (TARGET, website),
            WebSocketMessage::Untarget(website) => (UNTARGET, website)
        };

        let website_as_bytes = website.as_bytes();

        let mut bytes = Vec::with_capacity(1 + website_as_bytes.len());
        bytes.push(tag);
        bytes.extend_from_slice(website_as_bytes);

        bytes
    }
}
