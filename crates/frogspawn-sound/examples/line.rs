//! Holds a line open without a game, to try `frogspawn-alsa` and
//! `frogspawn-camera` against:
//! `cargo run -p frogspawn-sound --example line FOLDER [hears] [sees]`.
//! The camera is whichever PipeWire has under the name in `PIPEWIRE_NODE`,
//! without asking the desktop.

use frogspawn_sound::{Line, May, Sense};
use std::os::unix::net::UnixStream;

fn main() -> std::io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let folder = args.first().map_or(".", String::as_str);
    let may = May::default();
    may.set(Sense::Microphone, args.iter().any(|arg| arg == "hears"));
    may.set(Sense::Camera, args.iter().any(|arg| arg == "sees"));
    let asks = |sense| println!("It wants this: {sense:?}");
    let camera = || {
        // Never the real one.
        std::env::var_os("PIPEWIRE_NODE").ok_or(std::io::ErrorKind::NotFound)?;
        let run = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
        Ok(UnixStream::connect(format!("{run}/pipewire-0"))?.into())
    };
    let _line = Line::open(folder.as_ref(), "sound", "Trying", may, asks, camera)?;
    std::thread::sleep(std::time::Duration::from_secs(600));
    Ok(())
}
