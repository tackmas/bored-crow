pub mod group;
pub mod ipc;

// Std
use std::io::{Error as IoError, ErrorKind, Result as IoResult};
use std::borrow::{Cow};
use std::path::Path;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{Ordering};

// External
use futures::future::{select_all};

use interprocess::local_socket::tokio::Listener;

use futures::StreamExt;

use serde::{Deserialize, Serialize};

use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;
use tokio::task::LocalSet;

use windows::core::{BSTR, Error, HRESULT, w};
use windows::Win32::Foundation::WIN32_ERROR;
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, RegNotifyChangeKeyValue, REG_NOTIFY_CHANGE_LAST_SET, RegOpenKeyW
};
use wmi::{Variant, WMIConnection, WMIError};

// Local
use crate::{APP_NAME};
use crate::saved::{Disk};
use self::group::{Group, Error as GroupError, AllGroupUnblockers};
use self::group::block_config::{PROHIBIT_UNINSTALL_COUNT};
use self::ipc::{
    Notification, Notifier, RecievedConn, Request, 
    RequestError, Response, Responder, Server

};

use super::Shutdown;

pub(super) struct State {
    group_unblockers: AllGroupUnblockers,
    unblocked_groups: Vec<Group>,
    uninstall_tx: mpsc::Sender<Shutdown>,
    responders: Vec<Responder>,
    notifier: Option<Notifier>
}

impl State {
    pub(super) async fn load(uninstall_tx: mpsc::Sender<Shutdown>) -> Self {
        Self { 
            group_unblockers: load_and_block_groups().await,
            unblocked_groups: Vec::new(),
            uninstall_tx,
            responders: Vec::new(),
            notifier: None
        }
    }
    pub(super) async fn run(&mut self) {
        //std::thread::spawn(run_time_change_watcher);
        let local_set = LocalSet::new();

        local_set.run_until(async {
            tokio::task::spawn_local(async {
                // service_deletion_event_listener().await;
            });   

            self.run_server().await;
        }).await;
    }

    async fn run_server(&mut self) {
        let mut server = Server::new()
            .expect("o7");

        loop {
            tokio::select! {
                res = server.recv() => {
                    let recieved = res.expect("o7");

                    match recieved {
                        RecievedConn::Request(responder) => self.responders.push(responder),
                        RecievedConn::Subscription(notifier) => self.notifier = Some(notifier) 
                    }                    
                }
                (request, responder_i) = select_all_responders(&mut self.responders), 
                if !self.responders.is_empty() => {
                    self.handle_request(request, responder_i).await;
                }
                group = self.group_unblockers.select_all(), 
                if !self.group_unblockers.is_empty() => {
                    let Some(notifier) = &mut self.notifier else {
                        return;
                    };

                    let Err(io_error) = notifier.notify(&Notification::GroupBlockFinished(group)).await 
                    else {
                        return;
                    };

                    match io_error.kind() {
                        ErrorKind::ConnectionAborted => (),
                        _ => Err(io_error).unwrap()
                    };
                }
            }
        }
    }

    async fn handle_request(&mut self, request: IoResult<Request>, responder_i: usize) {
        let request = match request {
            Ok(request) => request,
            Err(err) => {
                match err.kind() {
                    ErrorKind::UnexpectedEof => {
                        self.responders.remove(responder_i);
                        return;
                    },
                    _ => panic!()
                };
            }
        };

        let response = match request {
            Request::QueryCanUninstall => {
                let can_uninstall = self.group_unblockers.is_empty();

                Response::QueryCanUninstall(can_uninstall)
            },
            Request::BlockGroup(group) => {
                let group_id = group.id();

                let res = self.group_unblockers
                    .block(group)
                    .await
                    .map_err(|_| RequestError::GroupIdInUse(group_id));

                Response::BlockGroup(res)
            },
            Request::QueryIsGroupLocked(group_id) => {
                let res = self.group_unblockers
                    .is_group_locked(group_id)
                    .await
                    .map(|is_locked| (group_id, is_locked))
                    .map_err(|group_error|
                        match group_error {
                            GroupError::GroupNotFound => RequestError::GroupNotFound(group_id),
                            _ => unreachable!()
                        }
                    );

                Response::QueryIsGroupLocked(res)
            },
            Request::UnblockGroup(group_id) => {
                let res = self.group_unblockers
                    .unblock(group_id)
                    .await
                    .map_err(|group_error| {
                        match group_error {
                            GroupError::GroupNotFound => RequestError::GroupNotFound(group_id),
                            GroupError::GroupIsLocked => RequestError::GroupIsLocked(group_id),
                            _ => unreachable!()
                        }
                    });

                Response::UnblockGroup(res)
            }
        } ;    
        self.responders[responder_i].send_response(&response).await.unwrap();
    }
}

// Panics if `responders` is empty
async fn select_all_responders(responders: &mut [Responder]) -> (IoResult<Request>, usize) {
    let recv_request_iter = responders
        .iter_mut()
        .map(|responder| Box::pin(
            responder.recv_request()
        ));

    let (request_res, responder_i, _) = select_all(recv_request_iter).await;

    (request_res, responder_i)
}

pub async fn load_and_block_groups() -> AllGroupUnblockers {
    let saved = match SavedState::load().await {
        Ok(saved) => saved,
        Err(_err) => return AllGroupUnblockers::new()
    };

    let mut group_unblockers = AllGroupUnblockers::with_capacity(saved.groups.len());

    group_unblockers
        .block_all(saved.groups)
        .await
        .expect("All groups' id are unique since it is checked when recieving a new group from GUI");

    group_unblockers
}

enum Action {
    None,
    Return
}

#[derive(Deserialize, Serialize)]
struct SavedState {
    groups: Vec<Group>
}

impl Disk for SavedState {
    const FILE_NAME: &str = "daemon";
}


pub fn can_uninstall() -> bool {
    let flag = PROHIBIT_UNINSTALL_COUNT.load(Ordering::SeqCst) == 0;

    println!("Can uninstall is {flag}");

    flag
}







/*
impl Serde for State {
    type Saved<'a> = SavedState<'a>;
    
    async fn from_saved(saved: Self::Saved<'static>) -> Self {
        let groups_iter = saved.groups
            .into_iter()
            .map(|saved_group| Group::from_saved(saved_group));

        let groups = {
            let groups_iter = saved.groups
                .into_iter()
                .map(|saved_group| Group::from_saved(saved_group));

            future::join_all(groups_iter).await
        };

        Self {
            groups,
        }
    }
    async fn to_saved(&self) -> Self::Saved<'_> {
        let saved_groups = {
            let saved_groups_iter = self.groups
                .iter()
                .map(|group| group.to_saved());

            future::join_all(saved_groups_iter).await
        };

        Self::Saved {
            groups: Cow::Owned(saved_groups)
        }
    }
}


*/













































async fn service_deletion_event_listener() -> Result<(), MyError> {
    let wmi_con = WMIConnection::with_namespace_path("root\\default").unwrap_or_else(|error| panic!("{:?}", MyError::from(error)));

    let registry_key_change_event_query = "SELECT * FROM RegistryKeyChangeEvent \
                                        WHERE Hive='HKEY_LOCAL_MACHINE' \
                                        AND KeyPath='SYSTEM\\\\CurrentControlSet\\\\Services\\\\Bored Crow'";

    let mut event_reciever = wmi_con.exec_notification_query_async(registry_key_change_event_query)
        .unwrap_or_else(|error| panic!("{:?}", MyError::from(error)));

    while let Some(event_res) = event_reciever.next().await {
        let event = event_res.unwrap_or_else(|error| panic!("{:?}", MyError::from(error)));

        let (std_reg_prov, get_security_descriptor)  = ("StdRegProv", "GetSecurityDescriptor");

        let in_params = wmi_con
            .get_object(std_reg_prov)
            .unwrap_or_else(|error| panic!("{:?}", MyError::from(error)))
            .get_method(get_security_descriptor)
            .unwrap_or_else(|error| panic!("{:?}", MyError::from(error)))
            .unwrap()
            .spawn_instance()
            .unwrap_or_else(|error| panic!("{:?}", MyError::from(error)));

        in_params.put_property("hDefKey", 2147483650u32).unwrap_or_else(|error| panic!("{:?}", MyError::from(error)));
        in_params.put_property("sSubKeyName", r"SYSTEM\\\\CurrentControlSet\\\\Services\\\\Bored Crow")
            .unwrap_or_else(|error| panic!("{:?}", MyError::from(error)));

        let out = wmi_con.exec_method(std_reg_prov, get_security_descriptor, Some(&in_params))
            .unwrap_or_else(|error| panic!("{:?}", MyError::from(error)))
            .unwrap();

        let variant = out.get_property("Descriptor")
            .unwrap_or_else(|error| panic!("{:?}", MyError::from(error)));

        let Variant::Object(security_descriptor) = variant else {
                panic!("{variant:?}");
            };

        let control_flags = match security_descriptor.get_property("ControlFlags").unwrap_or_else(|error| panic!("{:?}", MyError::from(error))) {
            Variant::UI4(v) => v,
            other => panic!("{other:?}"),
        };
            let se_dacl_present_true = 0b100;

        println!("SE_DACL_PRESENT: {}", control_flags & se_dacl_present_true);

        /* 

        // Set SE_DACL_PRESENT bit to true.
        let se_dacl_present_true = 0b100;
        security_descriptor.put_property("ControlFlags", control_flags | se_dacl_present_true);

        let a = match security_descriptor.get_property("DACL").unwrap() {
            Variant::Array(variants) => variants,
            other => panic!("{other:?}")
        };

        */
    }

    Ok(())
}

fn hklm_open_reg_key(reg_key_path: &'static str) -> Result<HKEY, Error> {
    let reg_key_path = Path::new(reg_key_path);
    let mut hkey = HKEY_LOCAL_MACHINE;
    
    for subkey in reg_key_path.iter() {
        let subkey = subkey
            .to_str()
            .expect("`subkey` was originally &str, so it is valid unicode");
        let lpsubkey = BSTR::from(subkey);

        let result = unsafe { RegOpenKeyW(hkey, &lpsubkey, &mut hkey) };
        
        if result.is_err() {
            return Err(Error::from(result));
        }
    }

    Ok(hkey)
}


use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW,
    DefWindowProcW,
    DispatchMessageW,
    GetMessageW,
    MSG,
    RegisterClassW,
    TranslateMessage,
    WINDOW_EX_STYLE, 
    WINDOW_STYLE, 
    WNDCLASSW,
    WM_TIMECHANGE
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_TIMECHANGE {
        // handle it: re-read local time, notify your logic, etc.
        println!("time change detected");
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub fn run_time_change_watcher() {
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap().into();
        let class_name = w!("Bored Crow Time Watcher");

        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class_name,
            None,
            WINDOW_STYLE::default(), // no WS_VISIBLE
            0, 0, 0, 0,
            None,
            None,
            Some(hinstance),
            None,
        ).unwrap();

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, Some(hwnd), 0, 0).into() {
            TranslateMessage(&msg).ok().unwrap();
            DispatchMessageW(&msg);
        }
    }
}

#[macro_export]
macro_rules! hklm_open_reg_key {
    ($($key:expr),*) => {
        let mut hkey = HKEY_LOCAL_MACHINE;
        $(
            let lpsubkey = w!($key);

            RegOpenKeyW(hkey, lpsubkey, &raw mut hkey)
        ),*

    };
}


#[derive(Debug)]
pub enum MyError {
    HResult(String),
    WMINotHRESULTError(WMIError)
}

impl From<WMIError> for MyError {
    fn from(value: WMIError) -> Self {
        match value {
            WMIError::HResultError { hres } => {
                let h_result = HRESULT(hres);

                MyError::HResult(h_result.message())
            }
            other => MyError::WMINotHRESULTError(other)
        }
    }
}