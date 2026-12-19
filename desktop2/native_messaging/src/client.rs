
use std::io::{self, ErrorKind, Read, Write};

use interprocess::local_socket::{ConnectOptions, Stream};

use super::{PASSWORD, ServerMessage};


#[derive(Debug)]
pub struct ClientConn(Stream);

impl ClientConn {
    pub fn connect(browser_names_json: &[u8]) -> io::Result<Self> {
        let local_socket_name = super::local_socket_name();

        let mut conn = ConnectOptions::new()
            .name(local_socket_name)
            .connect_sync()?;

        conn.write_all(PASSWORD)?;
        conn.flush()?;

        let len = u32::to_le_bytes(browser_names_json.len() as u32);

        conn.write_all(&len)?;

        conn.write_all(browser_names_json)?;

        Ok(Self(conn))
    }

    pub fn recv(mut self, buf: &mut Vec<u8>) -> io::Result<Self> {
        buf.clear();

        let mut len_buf = [0u8; 4];
        self.0.read_exact(&mut len_buf)?;

        let len = u32::from_le_bytes(len_buf) as usize;

        const MAX_MESSAGE_SIZE: usize = 1_000_000;

        if len > MAX_MESSAGE_SIZE {
            return Err(ErrorKind::InvalidData.into());
        }

        buf.resize(len, 0);

        self.0.read_exact(buf)?;

        let _msg = serde_json::from_slice::<ServerMessage<Vec<&str>>>(buf)?;

        let mut stdout = io::stdout().lock();
        stdout.write_all(&(buf.len() as u32).to_le_bytes())?;
        stdout.write_all(buf)?;
        stdout.flush()?;

        buf.clear();

        Ok(self)
    }
}