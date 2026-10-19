use std::process::ExitCode;

use interprocess::local_socket::Stream;

use desktop::ipc::{IPCClientExt, Request, Response};

fn main() -> ExitCode {
    tracing_subscriber::fmt::fmt()
        .with_env_filter("desktop=debug,can_uninstall=debug")
        .init();

    let stream = Stream::create_client().unwrap();

    let response = stream.send_request(Request::CanUninstall);

    match response {
        Response::CanUninstall => {
            println!("Can uninstall!");

            ExitCode::SUCCESS
        },
        Response::CanNotUninstall => {
            println!("Can not uninstall");
            ExitCode::FAILURE
        }
    }
}