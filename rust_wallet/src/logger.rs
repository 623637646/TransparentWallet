use log::LevelFilter;
use log::{Level, Metadata, Record};
use rx_rust::observer::Observer;
use rx_rust::subject::publish_subject::PublishSubject;
use rx_rust::subject::{SubjectExt, SubjectObservable};
use rx_rust::thread_mode::Shared;
use std::convert::Infallible;
use std::ops::Deref;
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub time_millis: u128,
    pub level: LogLevel,
    pub tag: String,
    pub msg: String,
}

static APP_LOGGER: LazyLock<AppLogger> = LazyLock::new(|| AppLogger(PublishSubject::shared()));

struct AppLogger(PublishSubject<'static, LogEntry, Infallible, Shared>);

impl log::Log for AppLogger {
    fn enabled(&self, _metadata: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        let entry = LogEntry {
            // A clock set before the epoch must not panic the logger itself, which every other
            // log call would then go through.
            time_millis: std::time::SystemTime::now()
                .duration_since(std::time::SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
            level: match record.level() {
                Level::Trace => LogLevel::Trace,
                Level::Debug => LogLevel::Debug,
                Level::Info => LogLevel::Info,
                Level::Warn => LogLevel::Warn,
                Level::Error => LogLevel::Error,
            },
            tag: record.target().to_string(),
            msg: record.args().to_string(),
        };
        let _ = self.0.clone().on_next(entry);
    }

    fn flush(&self) {}
}

/// What [`get_logger_observable`] returns: the log subject's observable side only.
pub type LogEntries = SubjectObservable<PublishSubject<'static, LogEntry, Infallible, Shared>>;

/// The log entries. The subject keeps its own type, so a subscriber reaches it without a box, and
/// the wrapper hides the observer side: only [`log::Log`] above pushes entries in.
pub fn get_logger_observable() -> LogEntries {
    if log::set_logger(APP_LOGGER.deref()).is_ok() {
        log::set_max_level(LevelFilter::Debug);
    }
    APP_LOGGER.0.clone().into_observable()
}
