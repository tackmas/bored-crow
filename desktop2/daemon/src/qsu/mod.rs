pub(crate) mod run;

// Std
use std::env;
use std::fs::OpenOptions;
use std::io::Write;
use std::process::{Command};

// External
use tokio::runtime::{Builder, Runtime};
use tokio::sync::mpsc;

use qsu::argp::{ArgParser, ArgsProc};
use qsu::rt::{Demise, InitCtx, RunCtx, RunEnv, SrvAppRt, SvcEvt, TermCtx, ServiceHandler};

// Local

use crate::APP_NAME;

use self::run::State;

enum _Error {
    InvalidMessage,
    UnknownId,
    AlreadyBlocked,
    IsLocked,
}

enum Shutdown {
    Restart,
    Uninstall
}

pub fn run_daemon() {
    ArgParser::new(APP_NAME, &mut Args)
        .regsvc_proc(|regsvc| regsvc.autostart())
        .runsvc_proc(|runctx| runctx.log_init(false))
        .proc()
        .unwrap();
}

struct Args;

impl ArgsProc for Args {
    type AppErr = AppError;

    fn build_apprt(&mut self, _runctx: &mut RunCtx) -> Result<SrvAppRt<Self::AppErr>, Self::AppErr> {
        let (restart_tx, shutdown_rx) = mpsc::channel(1);

        let rt_handler = {
            let uninstall_tx = restart_tx.clone();

            Box::new(
                Daemon::new_with(shutdown_rx, uninstall_tx)
            )
        };

        let svcevt_handler = Box::new(move |event| {
            println!("{event:?}");

            if let SvcEvt::Shutdown(Demise::Terminated) = event {
                log_to_file("Terminated");
                let _ = restart_tx.blocking_send(Shutdown::Restart);
            } else if let SvcEvt::Shutdown(Demise::Interrupted) = event {
                log_to_file("Interuppted");
            } else if let SvcEvt::Shutdown(Demise::ReachedEnd) = event {
                log_to_file("ReachedEnd");
            }
        });

        Ok(SrvAppRt::Sync {
            svcevt_handler,
            rt_handler
        })
    }
}

#[derive(Debug)]
pub struct AppError;

pub struct Daemon {
    state: State,
    runtime: Runtime,
    shutdown_rx: mpsc::Receiver<Shutdown>
}

impl Daemon {
    fn new_with(shutdown_rx: mpsc::Receiver<Shutdown>, uninstall_tx: mpsc::Sender<Shutdown>) -> Self {
        let runtime = Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .unwrap();
        
        let state = runtime.block_on(State::load(uninstall_tx));

        Self {
            state,
            runtime,
            shutdown_rx
        }
    }
}

impl ServiceHandler for Daemon {
    type AppErr = AppError;

    fn init(&mut self, _ictx: &mut InitCtx) -> Result<(), AppError> {
        Ok(())
    }

    fn run(&mut self, _re: &RunEnv) -> Result<(), AppError> {
        println!("a");
        log_to_file("run() started");

        self.runtime.block_on(async {
            tokio::select! {
                // TODO State::run is not cancel safe, perhaps some measures should be takes 
                // if this is a concern
                _ = self.state.run() => { log_to_file("state.run() finished"); },
                shutdown = self.shutdown_rx.recv() => { 
                    let shutdown = shutdown
                        .expect("`Sender` should always outlive `Reciever`");

                    log_to_file("shutdown signal received");

                    on_shutdown(shutdown)
                }
            }           
        });


        log_to_file("run() returning");
        Ok(())
    }

    fn shutdown(&mut self, _tctx: &mut TermCtx) -> Result<(), AppError> {
        // Useless function

        Ok(())
    }
}

fn on_shutdown(shutdown: Shutdown) {
    match shutdown {
        Shutdown::Restart => {
            let restarter_path = {
                let mut current_exe_path = env::current_exe().unwrap();

                current_exe_path.pop();
                current_exe_path.push("restarter.exe");
                current_exe_path
             };
            
            // Relevant to UNIX platforms only:
            // Parent (this binary) will exit after this call, and the child's parent will become `init`,
            // which periodically calls `wait` on the child, reaping it. 
            // Therefore no zombie process will be left behind.
            #[allow(clippy::zombie_processes)]
            Command::new(restarter_path)
                .spawn()
                .unwrap();
        },
        Shutdown::Uninstall => ()
    }
}

fn log_to_file(msg: &str) {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open("C:\\tackmas_debug.log")
        .unwrap();
    writeln!(file, "{}", msg).unwrap();
}



