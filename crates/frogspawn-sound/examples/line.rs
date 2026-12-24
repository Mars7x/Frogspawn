//! Holds a line open without a game, to try `native/sound.c` against:
//! `cargo run -p frogspawn-sound --example line FOLDER [hears]`.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let folder = args.next().unwrap_or_else(|| ".".to_owned());
    let hears = Arc::new(AtomicBool::new(args.next().is_some()));
    let asks = || println!("It wants the microphone");
    let _line = frogspawn_sound::Line::open(folder.as_ref(), "sound", "Trying", hears, asks)?;
    std::thread::sleep(std::time::Duration::from_secs(600));
    Ok(())
}
