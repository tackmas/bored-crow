
#[cfg(feature = "client")]
mod client;
#[cfg(feature = "client")]
pub use self::client::{ClientConn};

mod messages;

pub use self::messages::{BrowserNames, ServerMessage};

#[cfg(feature = "server")]
mod server;
#[cfg(feature = "server")]
pub use self::server::{Server, ServerConn, UnidentifiedConn};

use interprocess::local_socket::{GenericNamespaced, Name, ToNsName};

const PASSWORD: &[u8] = "ankara messi messi messi messsi messi".as_bytes();



fn local_socket_name() -> Name<'static> {
    const LOCAL_SOCKET_NAME: &str = "Antartica superserver";

    LOCAL_SOCKET_NAME
        .to_ns_name::<GenericNamespaced>()
        .unwrap()
}


