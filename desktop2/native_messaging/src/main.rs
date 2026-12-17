
use std::env::{self};
use std::fmt::{Debug};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Stdin};
use std::path::{PathBuf};
use std::thread::{self};
use std::time::{Duration};

use time::{OffsetDateTime};
use time::macros::{format_description};



use native_messaging::{ClientConn};

use tracing::{debug, error, Level};

use utils::{unwrap_res_or_log_break};

fn main() {
    init_tracing().unwrap();

    let mut stdin = io::stdin();
    let mut len_buf = [0u8; 4];

    loop {
        match stdin.read(&mut len_buf[..1]) {
            Ok(1) => break,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            _ => return
        }        
    }

    debug!("Read first byte from stdin");

    stdin
        .read_exact(&mut len_buf[1..])
        .unwrap_and_log_err("Error reading length size of the message from extension");

    let len = u32::from_ne_bytes(len_buf) as usize;

    let mut buf = vec![0u8; len];
    stdin
        .read_exact(&mut buf)
        .unwrap_and_log_err("Error reading message from extension");

    let json = String::from_utf8(buf)
        .expect("Messages from the extension is UTF-8");


    thread::spawn(|| {
        connect_to_daemon(json);
    });

    await_stdin_eof(&stdin);
}

fn init_tracing() -> io::Result<()> {
    let tracing_file_path = tracing_file_path()?;

    let tracing_file = File::options()
        .create_new(true)
        .write(true)
        .open(&tracing_file_path)
        .unwrap();

    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_line_number(true)
        .with_max_level(Level::TRACE)
        .with_writer(tracing_file)
        .init();

    Ok(())
}


fn tracing_file_path() -> io::Result<PathBuf> {
    let mut path = env::current_exe()?
        .parent()
        .expect("This executable always has a parent")
        .canonicalize()?;

    path.push("logs");

    fs::create_dir_all(&path).unwrap();

    let pid = std::process::id();
    let now = OffsetDateTime::now_local() 
        .unwrap()
        .format(
            format_description!(
                "[year]-[month]-[day] [hour].[minute].[second] [offset_hour \
                sign:mandatory].[offset_minute].[offset_second]"
            )
        )
        .unwrap();

    path.push(format!("{pid}-{now}.log"));   

    Ok(path)
}

fn connect_to_daemon(browser_names_json: String) {
    loop {
        let mut conn = loop {
            match ClientConn::connect(browser_names_json.as_bytes()) {
                Ok(conn) => break conn,
                Err(err) => {
                    debug!(?err, "Error connecting to daemon");
                    thread::sleep(Duration::from_secs(2));
                }
            };
        };

        let mut buf = Vec::new();

        loop {
            conn = unwrap_res_or_log_break!(
                conn.recv(&mut buf),
                |err| debug!(?err, "Error recieving message from daemon")
            )
        }        
    }
}



fn await_stdin_eof(mut stdin: &Stdin) {
    let mut buf = [0u8];

    match stdin.read_exact(&mut buf) {
        Ok(_) => error!("Recieved bytes from stdin after reading browser names"),
        Err(err) if err.kind() != ErrorKind::UnexpectedEof => error!(?err, "Error waiting for EOF on stdin"),
        _ => debug!("Stdin closed")
    }
} 

trait UnwrapAndLogErr {
    type Success;

    fn unwrap_and_log_err(self, err_msg: &str) -> Self::Success;
}

impl<T, E: Debug> UnwrapAndLogErr for Result<T, E> {
    type Success = T;

    fn unwrap_and_log_err(self, err_msg: &str) -> Self::Success {
        self.unwrap_or_else(|err| {
            error!(?err, "{err_msg}");
            panic!()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_init_tracing() {
        init_tracing().unwrap()
    }
}