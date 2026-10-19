cfg_select! {
    windows => {
        pub mod windows;
        use windows as platform;
    }
}

mod extension_conn;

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

use strum::IntoStaticStr;

use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio::task;
use tokio::time::{interval as async_interval, sleep as tokio_sleep, Duration};

use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::{Bytes, Error as TungsteniteError};
use tokio_tungstenite::tungstenite::protocol::{Message as Payload};

use tracing::{debug, error, info, info_span, Instrument, instrument, Span, trace, warn};
use tracing_subscriber::EnvFilter;

use self::extension_conn::{ExtensionConn, WebSocketMessage};

macro_rules! unwrap_or_log_and_return {
    (Result, $res:expr, $log_context:literal) => {
        match $res {
            Ok(v) => v,
            Err(err) => {
                tracing::error!(error = %err, "{}", $log_context);
                return;
            }
        }
    };
    (Option, $opt:expr, $log_context:literal) => {
        match $opt {
            Some(v) => v,
            None => {
                tracing::error!("{}", $log_context);
                return;
            }
        }
    };
}

static KILLER: OnceLock<Killer> = OnceLock::new();

pub struct Killer {
    sender: mpsc::Sender<Message> 
}

impl Killer {
    async fn init() {
        let (sender, reciever) = mpsc::channel(10);

        task::spawn(
            run_killer(KillReciever(reciever))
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
        targetable: Targetable, browsers_without_extension: bool
    ) {
        Killer::send(Message::Target { targetable, browsers_without_extension }).await;
    }
    pub async fn untarget(
        targetable: Targetable, browsers_without_extension: bool
    ) {
        Killer::send(Message::Untarget { targetable, browsers_without_extension }).await;
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Targetable {
    pub exes: Vec<PathBuf>,
    pub websites: Vec<String>,
}

#[derive(Debug, IntoStaticStr)]
enum Message {
    Target { targetable: Targetable, browsers_without_extension: bool },
    Untarget { targetable: Targetable, browsers_without_extension: bool },
}

// Its Sender counterpart must be the static `KILLER`. 
struct KillReciever(mpsc::Receiver<Message>);

impl KillReciever {
    async fn recv(&mut self) -> Message {
        self.0
            .recv()
            .await
            .expect("Sender half is 'static, and can therefore never be dropped")
    } 
}

#[instrument(skip_all)]
async fn run_killer(mut kill_reciever: KillReciever) -> Infallible {
    let mut half_sec_interval = async_interval(Duration::from_millis(500));
    let mut exes_to_kill = HashMap::new();  
    let mut browser_exes = Vec::new();
    let mut websites_to_kill = HashMap::new();
    let mut ext_cons = Vec::new();
    let mut target_browsers_without_extension_amount = 0;
    let (killed_browser_exe_tx, mut killed_browser_exe_rx) = mpsc::channel(2);
    let (ext_con_tx, mut ext_con_rx) = mpsc::channel(2);

    let listener = TcpListener::bind("127.0.0.1:47821")
        .await
        .unwrap();
    let mut pending_ext_cons_for_browser_exes = Vec::new();

    eprintln!("Listening");
    info!("yo");

    loop {
        tokio::select! {
            msg = kill_reciever.recv() => {
                info!(msg = <&'static str>::from(&msg), "Message recieved");

                handle_recieved_msg(
                    msg, 
                    &mut exes_to_kill, 
                    &mut websites_to_kill, 
                    &mut browser_exes, 
                    &mut ext_cons,
                    &mut target_browsers_without_extension_amount
                ).await;
            },
            res = listener.accept() => {
                handle_connection(res, ext_con_tx.clone()).await;
            },
            res = ext_con_rx.recv() => {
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
            _ = half_sec_interval.tick(), if !exes_to_kill.is_empty() && !websites_to_kill.is_empty()=> {
                scan_and_handle_targeted_processes(
                    &mut exes_to_kill, 
                    &mut browser_exes, 
                    &mut pending_ext_cons_for_browser_exes, 
                    killed_browser_exe_tx.clone()
                ).await;
            }
            res = killed_browser_exe_rx.recv() => {
                let browser_exe = res.expect(
                    "Sender half is always alive since it was created inside the function scope, \
                    and the function never returns (Infallible return type)"
                );

                let idx = pending_ext_cons_for_browser_exes
                    .iter()
                    .position(|(pending_browser_exe, _)| *pending_browser_exe == browser_exe)
                    .unwrap();

                pending_ext_cons_for_browser_exes.remove(idx);

                browser_exes.push(browser_exe);
            }
            idx = ext_con_demise_by_idx(&mut ext_cons), if !ext_cons.is_empty() => {
                let ext_con = ext_cons.swap_remove(idx);

                browser_exes.push(ext_con.browser_exe);
            }
        }
    }
}

async fn scan_and_handle_targeted_processes(
    exes_to_kill: &HashMap<PathBuf, u16>, 
    browser_exes: &mut Vec<PathBuf>,
    pending_ext_cons_for_browser_exes: &mut Vec<(PathBuf, oneshot::Sender<()>)>,
    killed_browser_exe_tx: mpsc::Sender<PathBuf>
) 
{
    if let Some(open_browser_exe) = platform::kill_exe_processes(&exes_to_kill, browser_exes) {
        let (sender, reciever) = oneshot::channel();

        pending_ext_cons_for_browser_exes.push((open_browser_exe.clone(), sender)); 

        handle_open_browser(open_browser_exe, reciever, killed_browser_exe_tx.clone()).await;
    }
}


async fn ext_con_demise_by_idx(ext_cons: &mut [ExtensionConn]) -> usize {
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
    ext_cons: &mut Vec<ExtensionConn>,
    target_browsers_without_extension_amount: &mut usize,
) {
    match msg {
        Message::Target { targetable, browsers_without_extension } => {
            let Targetable { exes, websites } = targetable;

            if *target_browsers_without_extension_amount == 0 {
                *browsers_exe = platform::get_browser_exes_on_system();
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
        Message::Untarget { targetable, browsers_without_extension } => {
            let Targetable { exes, websites } = targetable;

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
    extension_connection_sender: mpsc::Sender<ExtensionConn>
) {
    info!("Connection attempt recieved");

    task::spawn(
        async move {
            let (stream, _) = unwrap_or_log_and_return!(Result, connect_res, "Error accepting TcpStream");

            let mut ws_stream = {
                let ws_stream_res = tokio_tungstenite::accept_async(stream).await;
                unwrap_or_log_and_return!(Result, ws_stream_res, "Error accepting websocket connection")
            };

            let browser_res = unwrap_or_log_and_return!(
                Option, ws_stream.next().await, "No payload describing the browser recieved"
            );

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

            let browser_exe = platform::get_browser_exe(&browser).unwrap();

            let extension_connection = ExtensionConn::from(ws_stream, browser_exe);
            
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
    mut extension_connection: ExtensionConn, 
    websites_to_kill: &HashMap<String, u16>,
    extension_connections: &mut Vec<ExtensionConn>,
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
                platform::find_and_kill_processes(|exe_path| exe_path == open_browser_exe);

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

async fn write_to_all_websockets(ws_streams: &mut Vec<ExtensionConn>, msg: WebSocketMessage<'_>) {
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


/*
            let Some(count) = exes_to_kill_as_path.get_mut(&exe_path) else {
                eprintln!("{exe_path:?} is already not blocked (blocker.rs)");

                return;
            };

            *count -= 1;

            if *count == 0 {
                exes_to_kill_as_path.remove(&exe_path);
            } */
