mod action;
mod block;
mod grid;
mod settings;
mod modal;
mod svg;
mod utils;

use std::io::{ErrorKind, Result as IoResult};
use std::sync::{Mutex, mpsc as sync_mpsc};

use daemon::saved::{Disk, SaveSender};

use iced::{self, Element, Executor, Length, Size, Task};
use iced::widget::{
    Button, button, 
    Column, column,
    Container, container, center,
    Row, row,
    Text, text
};

use iced_futures::{MaybeSend};

use serde::{Deserialize, Serialize};

use tokio::runtime::{Builder, Runtime as TokioRuntime};
use tokio::time::{Duration};

use self::action::{Action, handle_modal_action, Save};
use self::block::{Block, SavedBlock};
use self::modal::construct_modal;
use self::settings::{SettingsMessage, SettingsState};
use self::utils::{SCREEN_SIZE};

fn main() {
    tracing_subscriber::fmt::fmt()
        .with_file(true)
        .with_line_number(true)
        .with_env_filter("desktop=debug,gui=debug")
        .init();

    iced::application(Gui::load, Gui::update, Gui::view)
        .executor::<Runtime>()
        .run()
        .unwrap();
}

struct Runtime(TokioRuntime);

impl Executor for Runtime {
    fn new() -> Result<Self, futures::io::Error>
    where
        Self: Sized
    {
        Builder::new_multi_thread()
            .enable_time()
            .enable_io()
            .max_blocking_threads(5)
            .thread_keep_alive(Duration::from_millis(500))
            .build()
            .map(Self)
    }
    fn spawn(&self, future: impl Future<Output = ()> + MaybeSend + 'static) {
        self.0.spawn(future);
    }
    fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        self.0.block_on(future)
    }
    fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = self.0.enter();
        f()
    }
}

cfg_select! {
    windows => { 
        fn run_daemon() {
            use std::env::current_exe;
            use std::os::windows::process::CommandExt;
            use std::path::Path;
            use std::process::Command;

            const DETACHED_PROCESS: u32 = 0x00000008;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;
            const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x01000000;

            let run_daemon = |daemon_exe_path: &Path| {
                Command::new(daemon_exe_path)
                    .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
                    .spawn()
            };

            let daemon_exe_path = {
                let current_exe = current_exe().unwrap();
                let dir = current_exe.parent().unwrap();

                dir.join("daemon.exe")
            };

            let Err(err) = run_daemon(&daemon_exe_path) else {
                println!("lol");
                return;
            };

            let daemon_exe_path = r"C:\Users\GTSA - Infinity\Developer\Projects\Bored Crow\desktop\target\debug\daemon.exe";
                
            if run_daemon(daemon_exe_path.as_ref()).is_ok() {
                return;
            }

        }
    }
}

#[macro_export]
macro_rules! child_modal {
    ($parent:expr, $child:path => $($variable:ident),+) => {
        match $parent {
            Some(m) => Some(unwrap_variant!(m, $child => $($variable),+)),
            None => None
        }
    };
}

#[derive(Clone)]
enum Route<F, O = ()> {
    Forward(F),
    Open(O),
}

impl<F, O> Route<F, O> {
    fn handle_route<T>(self, forward: impl FnOnce(F) -> T, open: impl FnOnce(O) -> T) -> T {
        match self {
            Route::Forward(msg) => forward(msg),
            Route::Open(msg) => open(msg),
        }
    }
}

#[derive(Clone)]
enum Message {
    Refresh,
    NavigateTo(Screen),

    Block(block::Message),
    Settings(SettingsMessage),
}

#[derive(Clone, Copy, Debug)]
enum Modal {
    Block,
    Settings,
}

#[derive(Clone, Copy, Debug)]
enum Screen {
    Block,
    Settings,
}

struct Gui {
    block: Block,
    settings: SettingsState,
    screen: Screen,
    modal: Option<Modal>,
    save_tx: SaveSender<SavedGui>
}

impl Gui {
    fn load() -> (Self, Task<Message>) {
        let runtime = Builder::new_current_thread()
            .enable_io()
            .build()
            .expect("ff15");

        let a = runtime.block_on(async {
            match SavedGui::load().await {
                Ok(saved) => {
                    Self::from_saved(saved).await
                },
                Err(err) => {
                    match err.kind() {
                        ErrorKind::UnexpectedEof => Self::new_with(),
                        _ => {
                            // FIXME handle old versions
                            Self::new_with()
                        }
                    }
                }
            }

        });

        println!("yo");

        a
    }

    fn new_with() -> (Self, Task<Message>) {
        let (block, task) = Block::new();
        let settings = SettingsState {  };

        let this = Self::from_child_states(block, settings);
        let task = task.map(Message::Block);

        (this, task)
    }

    async fn from_saved(saved: SavedGui) -> (Self, Task<Message>) {
        let (block, task) = Block::from_saved(saved.block).await;
        let settings = SettingsState {  };

        let this = Self::from_child_states(block, settings);
        let task = task.map(Message::Block);

        (this, task)
    }

    fn from_child_states(block: Block, settings: SettingsState) -> Self {
        let save_tx =  SaveSender::init_save_thread().unwrap();

        Self {
            block,
            settings,
            screen: Screen::Block,
            modal: None,
            save_tx
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Refresh => Task::none(),
            Message::NavigateTo(screen) => {
                self.screen = screen;

                Task::none()
            }
            Message::Block(msg) => {
                let action = self.block
                    .update(msg)
                    .map_task(Message::Block);

                debug_assert!(action.custom_opt.is_none(), "block::CA has zero variants");

                handle_modal_action(&mut self.modal, action.modal, || Modal::Block);

                match action.save {
                    Save::No => action.task,
                    Save::Yes { task_after_saving } => {
                        self.batch_action_save_tasks(task_after_saving, action.task)
                    }
                }
            }
            Message::Settings(msg) => {
                self.settings.update(msg);

                Task::none()
            }
        }
    }

    fn batch_action_save_tasks(
        &self, task_after_saving: Task<Message>, action_task: Task<Message>
    ) -> Task<Message> 
    {
        let saved = self.to_saved();
        let res = self.save_tx.save(saved);

        let save_task = Task::future(res)
            .discard()
            .chain(task_after_saving);

        Task::batch([action_task, save_task])
    }    
}

impl Gui {
    fn view(&self) -> Element<'_, Message> {
        let block = navigation_button("Block", Message::NavigateTo(Screen::Block));

        let settings = navigation_button("Settings", Message::NavigateTo(Screen::Settings));

        let Size { height: screen_height, .. } = *SCREEN_SIZE;

        let bottom_row = Row::with_children([block.into(), settings.into()])
            .width(Length::Fill)
            .height(screen_height / 20);

        let current_screen = Container::new(self.view_delegation(false))
            .width(Length::Fill)
            .height(Length::Fill);

        let all_content = Column::with_children([current_screen.into(), bottom_row.into()])
            .width(Length::Fill)
            .height(Length::Fill);

        if self.modal.is_some() {
            let modal_content = self.view_delegation(true);
            construct_modal(all_content, modal_content)
        } else {
            all_content.into()
        }
    }
    

    fn view_delegation(&self, show_modal: bool) -> Element<'_, Message> {
        match &self.screen {
            Screen::Block => self
                .block
                .view(show_modal)
                .map(Message::Block),
            Screen::Settings => self
                .settings
                .view(show_modal)
                .map(Message::Settings),
        }
    }
}

fn navigation_button(text_str: &'static str, msg: Message) -> Button<'static, Message> {
    Button::new(Text::new(text_str).center())
        .on_press(msg)
        .width(Length::Fill)
        .height(Length::Fill)
}

impl Gui {
    async fn save(&self) {
        let saved = self.to_saved();

        saved.save().await.unwrap();
    }
    fn to_saved(&self) -> SavedGui {
        SavedGui {
            block: self.block.to_saved()
        }
    }
}

#[derive(Deserialize, Serialize)]
struct SavedGui {
    block: SavedBlock
}

impl Disk for SavedGui {
    const RELATIVE_PATH: &str = "gui.json";
}

/*
mod state;

use std::io::Write;
use std::thread;
use std::time::{Duration, Instant};

use iced::{self, Element, Subscription, Task, window};
use iced::application::{BootFn};
use iced::widget::space;

use interprocess::local_socket::{ConnectOptions, GenericNamespaced, Stream, ToNsName};

use tokio::runtime::{Builder, Runtime};

use desktop::APP_NAME;

use desktop::ipc::{IPCClientExt, Signal};

use self::state::{Message as Message2, State};

impl BootFn<State, Message2> for fn(State) -> State {
    fn boot(&self) -> (State, Task<Message2>) {
        self()
    }
}

fn main() {
    notify_startup();

    iced::application(load_state, State::update, State::view)
        .subscription(State::subscription)
        .exit_on_close_request(false)
        .run()
        .unwrap();
}

fn load_state() -> State {
    let runtime = Builder::new_current_thread()
        .build()
        .expect("ff15");

    runtime.block_on(State::new())
}

enum Message {
    StateLoaded(State),
    State(state::Message),
    ExitRequest,
}

enum GUI {
    Unloaded,
    Loaded(State)
}

impl GUI {
    fn new() -> (Self, Task<Message>) {
        let state = Self::Unloaded;

        let task = Task::perform(State::new(), Message::StateLoaded);

        let stream = Stream::create_client()
            .unwrap_or_else(|_| {
                run_daemon();

                Stream::create_client().unwrap()
            });

        stream.send_signal(Signal::GUIStarted);

        (state, task)
    }
    fn update(&mut self, message: Message) -> Task<Message> {
        match (&mut *self, message) {
            (Self::Unloaded, Message::StateLoaded(state)) => {
                *self = Self::Loaded(state);

                Task::none()
            }
            (Self::Loaded(state), Message::State(msg)) => {
                let task = state.update(msg);

                task.map(Message::State)
            }
            (_, Message::ExitRequest) => {
                let stream = Stream::create_client().unwrap();

                stream.send_signal(Signal::GUIExited);

                iced::exit()
            }
            _ => Task::none(),
        }
    }
    fn view(&self) -> Element<'_, Message> {
        match self {
            Self::Unloaded => space().into(),
            Self::Loaded(data) => data.view().map(Message::State),
        }
    }
    fn subscription(&self) -> Subscription<Message> {
        window::close_requests().map(|_| Message::ExitRequest)
    }
}

fn send_ipc_message(message: u8) -> Result<Stream, ()> {
    use std::thread;
    use std::time::{Duration, Instant};

    let mut stream = match Stream::create_client() {
        Ok(stream) => {
            println!("Daemon is already running");

            stream
        }
        Err(_) => {
            println!("Daemon is not currently running");

            run_daemon();

            let timeout = Duration::from_secs(10);
            let start = Instant::now();

            loop {
                if let Ok(stream) = Stream::create_client() {
                    break stream;
                }

                if start.elapsed() > timeout {
                    panic!("Timed out waiting for daemon");
                }

                thread::sleep(Duration::from_secs(1));
            }
        }
    };

    stream.write_all(&[message]).unwrap();

    Ok(stream)
}

fn notify_startup() {
    let mut client = match Stream::create_client() {
        Ok(stream) => {
            println!("Daemon is already running");

            stream
        }
        Err(_) => {
            println!("Daemon is not currently running");

            run_daemon();

            let timeout = Duration::from_secs(10);
            let start = Instant::now();

            loop {
                thread::sleep(Duration::from_secs(2));

                if let Ok(stream) = Stream::create_client() {
                    break stream;
                } else if start.elapsed() > timeout {
                    panic!("Timed out waiting for daemon");
                }
            }
        }        
    };

    client.write_all(&[Signal::GUIStarted as u8]).unwrap();
}

cfg_select! {
    windows => { 
        fn run_daemon() {
            use std::env::current_exe;
            use std::os::windows::process::CommandExt;
            use std::process::Command;

            const DETACHED_PROCESS: u32 = 0x00000008;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;
            const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x01000000;

            let current_exe = current_exe().unwrap();
            let dir = current_exe.parent().unwrap();
            let daemon_exe_path = dir.join("daemon.exe");

            Command::new(daemon_exe_path)
                .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
                .spawn()
                .unwrap();
        }
    }
}

*/