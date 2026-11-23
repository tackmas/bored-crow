
use std::io::{self, ErrorKind, Result as IoResult};
use std::pin::{Pin, pin};

use futures::Stream;

use interprocess::local_socket::{ConnectOptions, GenericNamespaced, ToNsName};
use interprocess::local_socket::tokio::{Stream as Conn};

use serde::de::{DeserializeOwned};
use serde::{Deserialize, Serialize};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, Lines, BufReader as TokioBufReader};

use crate::APP_NAME;

pub(super) struct IPCConn(Lines<TokioBufReader<Conn>>);

impl IPCConn {
    pub(super) fn from_conn(conn: Conn) -> Self {
        Self(TokioBufReader::new(conn).lines())
    }

    pub(super) async fn connect(send_type: ClientRole) -> IoResult<Self> {
        let name = APP_NAME.to_ns_name::<GenericNamespaced>()?;

        let conn = ConnectOptions::new()
            .name(name)
            .connect_tokio()
            .await?;

        let mut s = Self::from_conn(conn);
        s.send(&send_type).await?;

        Ok(s)
    }

    pub(super) async fn send<T: Serialize>(&mut self, msg: &T) -> IoResult<()> {
        let mut json = serde_json::to_string(msg)?;
        json.push('\n');

        let conn = self.0.get_mut();
        conn.write_all(json.as_bytes()).await?;
        conn.flush().await?;

        Ok(())
    }

    pub(super) async fn recv<T: DeserializeOwned>(&mut self) -> IoResult<T> {
        let Some(line) = self.0.next_line().await? else {
            return Err(ErrorKind::UnexpectedEof.into());
        };
        
        Ok(serde_json::from_str(&line)?)
    }
}

 /* 
pub(super) enum Error {
    ConnClosed,
    Io(io::Error),
    Serde(serde_json::Error)
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Error::Io(error)
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Error::Serde(error)
    }
}

*/


#[derive(Deserialize, Serialize)]
pub(super) enum ClientRole {
    Requester,
    Subscriber,
}
