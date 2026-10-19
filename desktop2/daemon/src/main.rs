
use daemon::run_daemon;


fn main() {
    tracing_subscriber::fmt::fmt()
        .with_env_filter("daemon=debug")
        .init();

    run_daemon();
}