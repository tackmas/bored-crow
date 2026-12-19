
use daemon::service;

use daemon::browser::BrowserError;

type B = BrowserError;

impl B {
    fn lol()  {

    }
}

fn main() {
    tracing_subscriber::fmt::fmt()
        .with_env_filter("daemon=debug")
        .init();

    service::run_daemon();
}