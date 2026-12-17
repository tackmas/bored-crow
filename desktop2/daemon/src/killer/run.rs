use core::net::SocketAddr;

use std::collections::{HashMap};
use std::convert::Infallible;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc};

// use fastwebsockets::{Frame, Payload, Role, WebSocket};

use futures::{SinkExt, StreamExt};

use native_messaging::{ClientConn};

use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio::task;
use tokio::time::{interval as async_interval, timeout, sleep as tokio_sleep, Duration};

use tokio_tungstenite::tungstenite::protocol::{Message as Payload};

use tracing::{debug, error, info, info_span, Instrument, instrument, Span, trace, warn};
use tracing_subscriber::EnvFilter;

use utils::{unwrap_res_or_log_return};

use crate::browser::{BrowserExe};
use crate::enum_visible_windows::{self, Exe, WindowHandle};

use super::{Targets, unwrap_or_log_and_return};
use super::channel::{KillReciever, Message};
use super::extension_conn::{ExtensionConn, WebSocketMessage};

pub(super) struct State {
    targeted_exes: HashMap<PathBuf, u16>,
    targeted_websites: HashMap<PathBuf, u16>,
    browser_exes: Vec<BrowserExe>,
    extensions_conns: Vec<ExtensionConn>,
    killed_browser_exe_tx: mpsc::Sender<BrowserExe>,
    killed_browser_exe_rx: mpsc::Receiver<BrowserExe>
}



#[instrument(skip_all)]
pub(super) async fn run_killer(mut kill_reciever: KillReciever) -> Infallible {
    let mut half_sec_interval = async_interval(Duration::from_millis(500));
    let mut exes_to_kill = HashMap::new();  
    let mut browser_exes = Vec::new();
    let mut websites_to_kill = HashMap::new();
    let mut ext_cons = Vec::new();
    let mut target_browsers_without_extension_amount = 0;
    let (killed_browser_exe_tx, mut killed_browser_exe_rx) = mpsc::channel(10);
    let (ext_con_tx, mut ext_con_rx) = mpsc::channel(10);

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
                    &mut target_browsers_without_extension_amount,
                    &mut pending_ext_cons_for_browser_exes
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
            _ = half_sec_interval.tick(), if !(exes_to_kill.is_empty() && websites_to_kill.is_empty()) => {
                scan_and_handle_targeted_processes(
                    &exes_to_kill, 
                    &mut browser_exes, 
                    &mut pending_ext_cons_for_browser_exes, 
                    &killed_browser_exe_tx
                );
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

fn scan_and_handle_targeted_processes(
    targeted_exes: &HashMap<Arc<Path>, u16>,
    browser_exes: &mut Vec<BrowserExe>,
    pending_ext_cons_for_browser_exes: &mut Vec<(BrowserExe, oneshot::Sender<()>)>,
    killed_browser_exe_tx: &mpsc::Sender<BrowserExe>
) {
    kill_windows(|exe| {
        if let Some(idx) = browser_exes.iter().position(|browser_exe| *browser_exe.as_path_buf() == exe) 
        {
            let browser_exe = browser_exes.swap_remove(idx);
            handle_found_open_browser(
                browser_exe, 
                pending_ext_cons_for_browser_exes, 
                killed_browser_exe_tx.clone()
            );
        }

        targeted_exes.contains_key(exe.as_path())
    });
}

// If the given closure returns true, it will kill the window assoicated with the 
// given exe argument. 
fn kill_windows(mut predicate: impl FnMut(PathBuf) -> bool) {
    enum_visible_windows::enum_visible_windows(|window_handle| {
        let exe = window_handle.exe().unwrap();

        if predicate(exe) {
            let Err(err) = window_handle.kill() else {
                return;
            };
            error!(%err, "Error killing window");

            window_handle.force_kill().expect("o7");
        }
    })
    .unwrap();
}

fn handle_found_open_browser(
    open_browser_exe: BrowserExe,
    pending_ext_cons_for_browser_exes: &mut Vec<(BrowserExe, oneshot::Sender<()>)>,
    killed_browser_exe_tx: mpsc::Sender<BrowserExe>
)
{
    let (sender, reciever) = oneshot::channel();

    pending_ext_cons_for_browser_exes.push((open_browser_exe.clone(), sender)); 

    spawn_open_browser_kill_timer(open_browser_exe, reciever, killed_browser_exe_tx.clone());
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

async fn handle_extension_conn(
    conn: io::Result<UnidentifiedConn>,
    conn_tx: mpsc::Sender<ServerConn>
) {
    let conn = unwrap_res_or_log_return!(conn, |err| debug!(?err, "Error recieving extension conn"));

    task::spawn(async {
        let (conn, browser_names) = unwrap_res_or_log_return!(
            conn.handshake().await,
            |err| debug!(?err, "Error doing handshake with extension conn")
        );

        let all_browsers = BrowserExe::all_on_system();


    });
}


async fn handle_recieved_msg(
    msg: Message, 
    exes_to_kill: &mut HashMap<Arc<Path>, u16>, 
    websites_to_kill: &mut HashMap<Arc<str>, u16>,
    browsers_exe: &mut Vec<BrowserExe>,
    ext_cons: &mut Vec<ExtensionConn>,
    target_browsers_without_extension_amount: &mut usize,
    pending_ext_cons_for_browser_exes: &mut Vec<(BrowserExe, oneshot::Sender<()>)>
) {
    match msg {
        Message::Target { targetable, browsers_without_extension } => {
            let Targets { exes, websites } = targetable;

            if *target_browsers_without_extension_amount == 0 {
                *browsers_exe = BrowserExe::all_on_system();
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
            let Targets { exes, websites } = targetable;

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

                    pending_ext_cons_for_browser_exes.clear();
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

            let browser_exe = BrowserExe::find_exe_on_system(&browser).unwrap();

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
    websites_to_kill: &HashMap<Arc<str>, u16>,
    extension_connections: &mut Vec<ExtensionConn>,
    pending_ext_cons_for_browser_exes: &mut Vec<(BrowserExe, oneshot::Sender<()>)> ,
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

#[instrument(skip_all)]
fn spawn_open_browser_kill_timer(
    open_browser_exe: BrowserExe, 
    cancel_rx: oneshot::Receiver<()>,
    killed_browser_exe_tx: mpsc::Sender<BrowserExe>
) {
    const BROWSER_KILL_TIMER_DURATION: Duration = Duration::from_secs(15);

    info!(?open_browser_exe, ?BROWSER_KILL_TIMER_DURATION, "Spawning browser kill timer");

    task::spawn(async move {
        tokio::select! {
            _ = cancel_rx => {},
            _ = tokio_sleep(BROWSER_KILL_TIMER_DURATION) => {
                kill_windows(|exe| exe == *open_browser_exe.as_path_buf());

                killed_browser_exe_tx.send(open_browser_exe).await.expect(
                    "Receiver half lives in an infinite loop calling `recv()`, and is \
                    never dropped"
                );
            }
        }
    });
}

async fn connect_to_browser_timeout_or_kill(
    open_browser_exe: BrowserExe,
    killed_browser_exe_tx: mpsc::Sender<BrowserExe>
) {
    timeout(Duration::from_secs(15), future)
}

fn connect_to_open_browser(open_browser_exe: BrowserExe) {
    let (conn, browser_names) = ClientConn::connect()
}


// If the value as a result of untargetting is zero, this function returns the targeted key wrapped in Some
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