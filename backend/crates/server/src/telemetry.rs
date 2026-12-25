//! Structured logs on standard output.

use std::panic::{self, PanicHookInfo};

use tracing::level_filters::LevelFilter;
use tracing::{Subscriber, error};
use tracing_subscriber::Layer as _;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::fmt::{self, MakeWriter};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

use crate::composition::CRATES;
use crate::config::{LogFormat, LogLevel};

/// Called once, before anything is logged.
pub fn start(level: LogLevel, format: LogFormat) {
    subscriber(level, format, std::io::stdout).init();
    panic::set_hook(Box::new(log_panic));
}

fn subscriber<W>(
    level: LogLevel,
    format: LogFormat,
    writer: W,
) -> impl Subscriber + Send + Sync + 'static
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let lines = fmt::layer().with_writer(writer);
    let lines = match format {
        LogFormat::Text => lines.with_ansi(false).boxed(),
        // The innermost span is the request; there is no other one to list.
        LogFormat::Json => {
            let json = lines.json().flatten_event(true);
            json.with_span_list(false).boxed()
        }
    };
    tracing_subscriber::registry().with(lines.with_filter(filter(level)))
}

/// LOG_LEVEL is about Bullion. A library may log what a client sent, so it never gets below
/// warnings.
fn filter(level: LogLevel) -> Targets {
    let level = match level {
        LogLevel::Error => LevelFilter::ERROR,
        LogLevel::Warn => LevelFilter::WARN,
        LogLevel::Info => LevelFilter::INFO,
        LogLevel::Debug => LevelFilter::DEBUG,
        LogLevel::Trace => LevelFilter::TRACE,
    };
    Targets::new()
        .with_default(level.min(LevelFilter::WARN))
        .with_targets(CRATES.map(|name| (name, level)))
}

/// Where it happened, but not the message: that may contain anything.
fn log_panic(panic: &PanicHookInfo<'_>) {
    let place = panic.location().map(ToString::to_string);
    error!(place = place.as_deref().unwrap_or("unknown"), "panic");
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};

    use serde_json::Value;
    use tracing::subscriber::with_default;
    use tracing::{debug, error_span, info, trace, warn};

    use super::*;

    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<Vec<u8>>>);

    impl Write for Memory {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn logged(level: LogLevel, format: LogFormat, work: impl FnOnce()) -> String {
        let memory = Memory::default();
        let writer = memory.clone();
        with_default(subscriber(level, format, move || writer.clone()), work);
        let bytes = memory.0.lock().unwrap().clone();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn each_level_shows_itself_and_everything_more_serious() {
        for (level, own, of_libraries) in [
            (LogLevel::Error, "E", "E"),
            (LogLevel::Warn, "EW", "EW"),
            (LogLevel::Info, "EWI", "EW"),
            (LogLevel::Debug, "EWID", "EW"),
            (LogLevel::Trace, "EWIDT", "EW"),
        ] {
            let text = logged(level, LogFormat::Json, || {
                error!("E");
                warn!("W");
                info!("I");
                debug!("D");
                trace!("T");
                error!(target: "hyper::proto", "e");
                warn!(target: "hyper::proto", "w");
                info!(target: "hyper::proto", "i");
                debug!(target: "hyper::proto", "d");
                trace!(target: "hyper::proto", "t");
            });
            let lines = text.lines().map(|l| serde_json::from_str(l).unwrap());
            let shown: String = lines
                .map(|line: Value| line["message"].as_str().unwrap().to_owned())
                .collect();
            assert_eq!(shown, format!("{own}{}", of_libraries.to_lowercase()));
        }
    }

    #[test]
    fn both_formats_show_the_fields_of_the_line_and_of_the_request() {
        let work = || {
            let span = error_span!("request", request_id = "req_1");
            span.in_scope(|| info!(status = 200, "request finished"));
        };
        let line: Value =
            serde_json::from_str(&logged(LogLevel::Info, LogFormat::Json, work)).unwrap();
        assert_eq!(line["span"]["request_id"], "req_1");
        assert_eq!(line["status"], 200);
        assert_eq!(line["level"], "INFO");
        assert!(line["timestamp"].as_str().unwrap().ends_with('Z'));
        let text = logged(LogLevel::Info, LogFormat::Text, work);
        assert!(text.contains(r#"request_id="req_1""#), "{text}");
        assert!(text.contains("request finished status=200"), "{text}");
        assert!(!text.contains('\u{1b}'), "colour codes: {text}");
    }

    #[test]
    fn a_panic_is_logged_with_its_place_but_not_its_message() {
        let before = panic::take_hook();
        panic::set_hook(Box::new(log_panic));
        let text = logged(LogLevel::Error, LogFormat::Json, || {
            let span = error_span!("request", request_id = "req_1");
            let failing = || span.in_scope(|| panic!("private text"));
            assert!(panic::catch_unwind(panic::AssertUnwindSafe(failing)).is_err());
        });
        panic::set_hook(before);
        let line: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(line["message"], "panic");
        assert_eq!(line["span"]["request_id"], "req_1");
        assert!(line["place"].as_str().unwrap().contains("telemetry.rs:"));
        assert!(!text.contains("private"), "{text}");
    }
}
