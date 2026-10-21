
use daemon::service;


fn main() {
    tracing_subscriber::fmt::fmt()
        .with_env_filter("daemon=debug")
        .init();

    service::run_daemon();
}