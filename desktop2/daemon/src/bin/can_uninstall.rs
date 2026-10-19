use std::process::ExitCode;

use tokio::runtime::{Builder};

use daemon::{Request, Requester, Response};

fn main() -> ExitCode {
    tracing_subscriber::fmt::fmt()
        .with_env_filter("desktop=debug,can_uninstall=debug")
        .init();

    let runtime = Builder::new_current_thread()
        .build()
        .expect("o7");

    let response = runtime.block_on(async {
        let mut requester = Requester::new().await.unwrap();

        requester.request(&Request::QueryCanUninstall).await.unwrap()
    });

    let Response::QueryCanUninstall(can_uninstall) = response else {
        panic!("Recieved wrong response");
    };

    if can_uninstall {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}