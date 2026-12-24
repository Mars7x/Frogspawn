//! What the app and all it's made of say of how they're doing, on standard
//! error. `RUST_LOG` says how much, as `info` or `debug`: errors alone if it
//! isn't set.

use log::{LevelFilter, Log, Metadata, Record};
use std::io::Write as _;

struct Messages;

impl Log for Messages {
    fn enabled(&self, about: &Metadata) -> bool {
        about.level() <= log::max_level()
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            let (level, from) = (record.level(), record.target());
            // Nobody may be listening.
            let _ = writeln!(std::io::stderr(), "[{level} {from}] {}", record.args());
        }
    }

    fn flush(&self) {}
}

pub fn start() {
    let asked = std::env::var("RUST_LOG").ok();
    log::set_max_level(how_much(asked.as_deref()));
    // Only fails if there's one already.
    let _ = log::set_logger(&Messages);
}

fn how_much(asked: Option<&str>) -> LevelFilter {
    let asked = asked.and_then(|asked| asked.trim().parse().ok());
    asked.unwrap_or(LevelFilter::Error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_errors_unless_more_is_asked_for() {
        assert_eq!(how_much(None), LevelFilter::Error);
        assert_eq!(how_much(Some("nonsense")), LevelFilter::Error);
        assert_eq!(how_much(Some("info")), LevelFilter::Info);
        assert_eq!(how_much(Some("OFF")), LevelFilter::Off);
    }
}
