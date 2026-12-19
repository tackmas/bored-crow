
use std::io::{self, ErrorKind};

use interprocess::local_socket::{ListenerOptions};
use interprocess::local_socket::tokio::{Listener, Stream};
use interprocess::local_socket::traits::tokio::{Listener as ListenerT};


use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::time::{Duration, timeout};


use super::{BrowserNames, PASSWORD, ServerMessage};

#[derive(Debug)]
pub struct Server(Listener);

impl Server {
    pub fn create() -> io::Result<Self> {
        ListenerOptions::new()
            .name(super::local_socket_name())
            .create_tokio()
            .map(Self)
    }
    pub async fn accept(&self) -> io::Result<UnidentifiedConn> {
        self.0
            .accept()
            .await
            .map(UnidentifiedConn)
    }
}

#[derive(Debug)]
pub struct UnidentifiedConn(Stream);

impl UnidentifiedConn {
    pub async fn handshake(mut self) -> io::Result<(ServerConn, BrowserNames)> {
        timeout(Duration::from_secs(3), async {
            let mut password_buf = [0u8; PASSWORD.len()];

            self.0
                .read_exact(&mut password_buf)
                .await?;

            if password_buf != PASSWORD {
                return Err(ErrorKind::InvalidData.into());
            }

            let len = self.0.read_u32_le().await? as usize;
            let mut buf = vec![0u8; len];

            self.0.read_exact(&mut buf).await?;

            let server_conn = ServerConn::from_conn(self.0);
            let browser_names = serde_json::from_slice(&buf)
                .map(BrowserNames)?;

            Ok((server_conn, browser_names))
        })
        .await
        .map_err(|_| ErrorKind::TimedOut.into())
        .flatten()
    }
}


#[derive(Debug)]
pub struct ServerConn(BufReader<Stream>);

impl ServerConn {
    fn from_conn(conn: Stream) -> Self {
        Self(BufReader::new(conn))
    }

    pub async fn send(&mut self, msg: &ServerMessage<&[&str]>) -> io::Result<()> {
        let json = serde_json::to_string(msg)?;
        let json_bytes = json.as_bytes();
        let len = json_bytes.len();

        self.0.write_u32_le(len as u32).await?;
        self.0.write_all(json_bytes).await?;

        Ok(())
    }
}






