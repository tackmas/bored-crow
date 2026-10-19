cfg_select! {
    windows => {
        mod windows;

        pub use windows::*;
    }
}

use core::net::SocketAddr;

use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::ffi::OsString;
use std::fmt::Debug;
use std::hash::Hash;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

// use fastwebsockets::{Frame, Payload, Role, WebSocket};

use futures::{SinkExt, StreamExt};

use serde::{Deserialize, Serialize};

use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio::task;
use tokio::time::{interval as async_interval, sleep as tokio_sleep, Duration};

use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::{Bytes, Error as TungsteniteError};
use tokio_tungstenite::tungstenite::protocol::{Message as Payload};

use tracing::{debug, error, info, info_span, Instrument, instrument, Span, trace, warn};
use tracing_subscriber::EnvFilter;

use crate::impl_deref_mut_for_newtype;

static KILLER: OnceLock<Killer> = OnceLock::new();

pub struct Killer {
    sender: mpsc::Sender<Message> 
}

impl Killer {
    async fn init() {
        let (sender, reciever) = mpsc::channel(10);

        task::spawn(
            run_killer(reciever)
        );

        let _res = KILLER.set(Killer { sender });
    }
    async fn get() -> &'static Self {
        match KILLER.get() {
            Some(killer) => killer,
            None => {
                Killer::init().await;

                KILLER.get().expect("Killer::init() initializes the OnceLock")
            }
        }
    }
    async fn send(msg: Message) {
        let killer = Killer::get().await;

        killer.sender.send(msg)
            .await
            .expect(
                "Reciever should never be dropped, since it lives forever \
                in a loop in `run_killer()` after `self` has been initialized"
            );       
    }
    pub async fn target(
        exes: Vec<PathBuf>, websites: Vec<String>, browsers_without_extension: bool
    ) {
        Killer::send(Message::Target { exes, websites, browsers_without_extension }).await;
    }
    pub async fn untarget(
        exes: Vec<PathBuf>, websites: Vec<String>, browsers_without_extension: bool
    ) {
        Killer::send(Message::Untarget { exes, websites, browsers_without_extension }).await;
    }
}

#[derive(Debug)]
enum Message {
    Target { exes: Vec<PathBuf>, websites: Vec<String>, browsers_without_extension: bool },
    Untarget { exes: Vec<PathBuf>, websites: Vec<String>, browsers_without_extension: bool },
}

#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ExePath(Arc<Path>);

impl Borrow<Path> for ExePath {
    fn borrow(&self) -> &Path {
        &self.0
    }
}

impl_deref_mut_for_newtype!(ExePath, Arc<Path>);

#[instrument(skip_all)]
async fn run_killer(mut receiver: mpsc::Receiver<Message>) -> Infallible {
    let mut half_sec_interval = async_interval(Duration::from_millis(500));
    let mut exes_to_kill_as_path = HashMap::new();  
    let mut browsers_exes = Vec::new();
    let mut websites_to_kill = HashMap::new();
    let mut ext_cons = Vec::new();
    let mut target_browsers_without_extension_amount = 0;
    let (killed_browser_exe_sender, mut killed_browser_exe_reciever) = mpsc::channel(2);

    let listener = TcpListener::bind("127.0.0.1:47821")
        .await
        .unwrap();
    let (ext_con_sender, mut ext_con_reciever) = mpsc::channel(2);
    let mut pending_ext_cons_for_browser_exes = Vec::new();

    eprintln!("Listening");
    info!("yo");

    loop {
        tokio::select! {
            res = receiver.recv() => {
                let msg = res.expect("Sender half is 'static, and can therefore never be dropped");
                info!(?msg, "Message recieved");

                handle_recieved_msg(
                    msg, 
                    &mut exes_to_kill_as_path, 
                    &mut websites_to_kill, 
                    &mut browsers_exes, 
                    &mut ext_cons,
                    &mut target_browsers_without_extension_amount
                ).await;
            },
            res = listener.accept() => {
                handle_connection(res, ext_con_sender.clone()).await;
            },
            res = ext_con_reciever.recv() => {
                let ws_stream = res.expect(
                    "Sender half is always alive since it was created inside the function scope, \
                    and the function never returns (Infallible return type)"
                );
                handle_new_extension_connection(
                    ws_stream, 
                    &websites_to_kill, 
                    &mut ext_cons, 
                    &mut pending_ext_cons_for_browser_exes
                ).await;
            }
            _ = half_sec_interval.tick() => {
                if let Some(open_browser_exe) = kill_exe_processes(&exes_to_kill_as_path, &mut browsers_exes) {
                    let (sender, reciever) = oneshot::channel();

                    pending_ext_cons_for_browser_exes.push((open_browser_exe.clone(), sender)); 

                    handle_open_browser(open_browser_exe, reciever, killed_browser_exe_sender.clone()).await;
                }
            }
            res = killed_browser_exe_reciever.recv() => {
                let browser_exe = res.expect(
                    "Sender half is always alive since it was created inside the function scope, \
                    and the function never returns (Infallible return type)"
                );

                let idx = pending_ext_cons_for_browser_exes
                    .iter()
                    .position(|(pending_browser_exe, _)| *pending_browser_exe == browser_exe)
                    .unwrap();

                pending_ext_cons_for_browser_exes.remove(idx);

                browsers_exes.push(browser_exe);
            }
            idx = ext_con_demise_by_idx(&mut ext_cons), if !ext_cons.is_empty() => {
                let ext_con = ext_cons.swap_remove(idx);

                browsers_exes.push(ext_con.browser_exe);
            }
        }
    }
}


async fn ext_con_demise_by_idx(ext_cons: &mut [ExtensionConnection]) -> usize {
    let ext_cons = ext_cons
        .into_iter()
        .map(|ext_con| Box::pin(async move {
            match ext_con.ws_stream.next().await {
                Some(_) => error!(""),
                None => ()
            }
        }));

    let (_, idx, _) = futures::future::select_all(ext_cons).await;

    idx
}

async fn handle_recieved_msg(
    msg: Message, 
    exes_to_kill: &mut HashMap<PathBuf, u16>, 
    websites_to_kill: &mut HashMap<String, u16>,
    browsers_exe: &mut Vec<PathBuf>,
    ext_cons: &mut Vec<ExtensionConnection>,
    target_browsers_without_extension_amount: &mut usize,
) {
    match msg {
        Message::Target { exes, websites, browsers_without_extension } => {
            if *target_browsers_without_extension_amount == 0 {
                *browsers_exe = get_browser_exes_on_system();
            }

            *target_browsers_without_extension_amount += browsers_without_extension as usize;

            for exe in exes {
                let count = exes_to_kill.entry(exe).or_insert(0);

                *count += 1;                
            }

            for website in websites {
                if let Some(count) = websites_to_kill.get_mut(&website) {
                    *count += 1;
                    continue;
                }

                write_to_all_websockets(ext_cons, WebSocketMessage::Target(&website)).await;

                websites_to_kill.insert(website, 1);
            }
        }
        Message::Untarget { exes, websites, browsers_without_extension } => {
            *target_browsers_without_extension_amount -= browsers_without_extension as usize;

            if *target_browsers_without_extension_amount == 0 {
                browsers_exe.clear();
            }
            for exe in exes {
                untarget(exes_to_kill, exe);
            }

            for website in websites {
                if let Some(removed_website) = untarget(websites_to_kill, website) {
                    write_to_all_websockets(ext_cons, WebSocketMessage::Untarget(&removed_website)).await;
                }
            }
        }
        
    }
}

#[instrument(skip_all)]
async fn handle_connection(
    connect_res: io::Result<(TcpStream, SocketAddr)>, 
    extension_connection_sender: mpsc::Sender<ExtensionConnection>
) {
    info!("Connection attempt recieved");

    task::spawn(
        async move {
            let stream = match connect_res {
                Ok((stream, _)) => stream,
                Err(err) => {
                    error!(error = %err, "Error accepting TcpStream");

                    return;
                }
            };

            let mut ws_stream = match tokio_tungstenite::accept_async(stream).await {
                Ok(ws_stream) => ws_stream,
                Err(err) => {
                    error!(error = %err, "Error accepting websocket connection");

                    return;
                }
            };

            let browser_res = match ws_stream.next().await {
                Some(res) => res,
                None => {
                    error!("No payload describing the browser recieved");

                    return;
                }
            };

            let browser = match browser_res {
                Ok(browser) => {
                    if let Payload::Text(browser) = browser {
                        String::from(&*browser)
                    } else {
                        error!("Payload describing the browser is the wrong variant");
                        return;
                    }
                },
                Err(err) => {
                    error!(%err, "Error recieving payload describing the payload");
                    return;
                }
            };

            let browser_exe = get_browser_exe(&browser).unwrap();

            let extension_connection = ExtensionConnection::from(ws_stream, browser_exe);
            
            extension_connection_sender.send(extension_connection).await.expect(
                "Reciever half is always alive since it was created inside the function scope, \
                of `run_killer`, which never returns (Infallible return type)"
            );
        }
        .instrument(Span::current())
    );
}


#[instrument(skip_all)]
async fn handle_new_extension_connection(
    mut extension_connection: ExtensionConnection, 
    websites_to_kill: &HashMap<String, u16>,
    extension_connections: &mut Vec<ExtensionConnection>,
    pending_ext_cons_for_browser_exes: &mut Vec<(PathBuf, oneshot::Sender<()>)> ,
) {
    for website in websites_to_kill.keys() {
        info!(%website, "Sending website to kill to extension client");
        let res = extension_connection.send_msg(WebSocketMessage::Target(website)).await;

        if let Err(err) = res {
            error!(%err, "Error sending payload to websocket stream");

            continue;
        }
    }

    let (_, pending_extension_connection) = {
        let idx = pending_ext_cons_for_browser_exes
            .iter()
            .position(|(browser_exe, _)| {
                *browser_exe == extension_connection.browser_exe 
            })
            .unwrap();

        pending_ext_cons_for_browser_exes.swap_remove(idx)
    };


    pending_extension_connection.send(()).unwrap();

    extension_connections.push(extension_connection);
}

#[instrument]
async fn handle_open_browser(
    open_browser_exe: PathBuf, 
    extension_connection_found_notifyer: oneshot::Receiver<()>,
    killed_browser_exe_sender: mpsc::Sender<PathBuf>
) {
    info!(?open_browser_exe, "Handling open browser");

    task::spawn(async move {
        tokio::select! {
            res = extension_connection_found_notifyer => {
                res.unwrap();
            },
            _ = tokio_sleep(Duration::from_secs(15)) => {
                find_and_kill_processes(|exe_path| exe_path == open_browser_exe);

                killed_browser_exe_sender.send(open_browser_exe).await.expect(
                    "Reciever half lives in a infinite loop calling `recv()`, and is \
                    never dropped"
                );
            }
        }
    });
}





fn untarget<K>(targeted: &mut HashMap<K, u16>, remove_target: K) -> Option<K>
where 
    K: std::fmt::Debug + std::hash::Hash + Eq,
{
    let Some(count) = targeted.get_mut(&remove_target) else {
        eprintln!("{remove_target:?} is already not blocked (blocker.rs)");

        return None;
    };

    *count -= 1;

    if *count == 0 {
        targeted.remove(&remove_target);

        Some(remove_target)
    } else {
        None
    }
}

async fn write_to_all_websockets(ws_streams: &mut Vec<ExtensionConnection>, msg: WebSocketMessage<'_>) {
    let mut i = 0;
    while i < ws_streams.len() {
        let res = ws_streams[i].send_msg(msg).await;

        if res.is_err() {
            ws_streams.swap_remove(i);
            continue;
        };
        i += 1;
    }
}

fn unquote(os_string: OsString) -> PathBuf {
    let mut encoded_bytes = os_string
        .into_encoded_bytes();

    let Some(start) = encoded_bytes
        .iter()
        .position(|&b| b != b'"') 
    else {
        return PathBuf::new();
    };

    let end = encoded_bytes
        .iter()
        .rposition(|&b| b != b'"')
        .expect("`start` exists, so there must be a non-quote char");

    encoded_bytes.truncate(end + 1);
    encoded_bytes.drain(..start);

    // SAFETY: the slice comes from `into_encoded_bytes` and is only trimmed
    // at ASCII `"` boundaries, which is a valid split point.
    unsafe {
        OsString::from_encoded_bytes_unchecked(encoded_bytes)
    }
    .into()
}  

#[derive(Clone, Copy)]
enum WebSocketMessage<'a> {
    Target(&'a str),
    Untarget(&'a str)
}

impl<'a> WebSocketMessage<'a> {
    fn into_bytes(self) -> Vec<u8> {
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

struct ExtensionConnection {
    ws_stream: WebSocketStream<TcpStream>,
    browser_exe: PathBuf
}

impl ExtensionConnection {
    fn from(ws_stream: WebSocketStream<TcpStream>, browser_exe: PathBuf) -> Self {
        Self {
            ws_stream,
            browser_exe
        }
    }
    async fn send_msg(&mut self, msg: WebSocketMessage<'_>) -> Result<(), TungsteniteError> {
        let payload = Payload::Binary(Bytes::from_owner(msg.into_bytes()));
        self.ws_stream.send(payload).await
    }
}


/*
            let Some(count) = exes_to_kill_as_path.get_mut(&exe_path) else {
                eprintln!("{exe_path:?} is already not blocked (blocker.rs)");

                return;
            };

            *count -= 1;

            if *count == 0 {
                exes_to_kill_as_path.remove(&exe_path);
            } */
