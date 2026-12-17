#[macro_export]
macro_rules! unwrap_opt_or_log_break {
    ($opt:expr, $log:expr) => {
        match $opt {
            Some(v) => v,
            None => {
                $log;
                break;
            }
        }
    };
}

#[macro_export]
macro_rules! unwrap_opt_or_log_continue {
    ($opt:expr, $log:expr) => {
        match $opt {
            Some(v) => v,
            None => {
                $log;
                continue;
            }
        }
    };
}

#[macro_export]
macro_rules! unwrap_opt_or_log_return {
    ($opt:expr, $log:expr) => {
        match $opt {
            Some(v) => v,
            None => {
                $log;
                return;
            }
        }
    };
}

#[macro_export]
macro_rules! unwrap_res_or_log_break {
    ($res:expr, $log:expr) => {
        match $res {
            Ok(v) => v,
            Err(err) => {
                $log(err);
                break;
            }
        }
    };
}

#[macro_export]
macro_rules! unwrap_res_or_log_continue {
    ($res:expr, $log:expr) => {
        match $res {
            Ok(v) => v,
            Err(err) => {
                $log(err);
                continue;
            }
        }
    };
}

#[macro_export]
macro_rules! unwrap_res_or_log_return {
    ($res:expr, $log:expr) => {
        match $res {
            Ok(v) => v,
            Err(err) => {
                $log(err);
                return;
            }
        }
    };
}