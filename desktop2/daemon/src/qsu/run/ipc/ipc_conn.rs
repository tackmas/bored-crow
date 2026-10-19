
use std::io::{ErrorKind, Result as IoResult};
use std::pin::{Pin, pin};

use futures::Stream;

use interprocess::local_socket::{ConnectOptions, GenericNamespaced, ToNsName};
use interprocess::local_socket::tokio::{Stream as Conn};

use serde::de::{DeserializeOwned};
use serde::{Deserialize, Serialize};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, Lines as TokioLines, BufReader as TokioBufReader};

use crate::APP_NAME;

pub(super) struct IPCConn(TokioBufReader<Conn>);

impl IPCConn {
    pub(super) fn from_conn(conn: Conn) -> Self {
        Self(TokioBufReader::new(conn))
    }

    pub(super) async fn connect(send_type: SendType) -> IoResult<Self> {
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
        conn.flush().await
    }

    pub(super) async fn recv<T: DeserializeOwned>(&mut self) -> IoResult<T> {
        let mut line = String::new();

        if self.0.read_line(&mut line).await? == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }

        Ok(serde_json::from_str(&line)?)
    }
    pub(super) async fn lines(self) -> Lines {
        Lines(self.0.lines())
    }
}

pub(super) struct Lines(TokioLines<TokioBufReader<Conn>>);

impl Lines {
    pub(super) async fn next_line(&mut self) -> IoResult<Option<String>> {
        self.0.next_line().await
    }
}

#[derive(Deserialize, Serialize)]
pub(super) enum SendType {
    Subscribe,
    Request,
}

