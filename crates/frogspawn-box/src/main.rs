//! Starts a program that can't reach the sockets that have no file.
//!
//! A game runs in a sandbox of its own, but one with the internet can still
//! reach the desktop's X11 socket, which is found by name and not by file. So
//! this runs inside the sandbox first: it gives up that reach for good
//! (Landlock's "abstract socket" scope), then becomes the game, which sees no
//! more of the environment than it needs.
//!
//! A game that starts `xdg-open` gets this too, by that name: it sends the link
//! to Frogspawn, as the desktop is out of reach.
//!
//! `frogspawn-box PROGRAM ARGS...`: what's open as its input is the game's only
//! way to a display.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixDatagram;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Stdio;

/// Landlock's `LANDLOCK_SCOPE_ABSTRACT_UNIX_SOCKET`.
const ABSTRACT_SOCKETS: u64 = 1;

/// `struct landlock_ruleset_attr`.
#[repr(C)]
struct Rules {
    files: u64,
    network: u64,
    scoped: u64,
}

fn succeeded(result: libc::c_long) -> Result<libc::c_long> {
    match result {
        -1 => Err(Error::last_os_error()),
        result => Ok(result),
    }
}

/// Gives up reaching abstract sockets from outside, for this program and all
/// that it starts.
fn give_up_abstract_sockets() -> Result<()> {
    let rules = Rules {
        files: 0,
        network: 0,
        scoped: ABSTRACT_SOCKETS,
    };
    // SAFETY: plain system calls. `rules` outlives the first, which reads
    // exactly its size; the others take only numbers.
    unsafe {
        let set = succeeded(libc::syscall(
            libc::SYS_landlock_create_ruleset,
            &raw const rules,
            size_of::<Rules>(),
            0,
        ))?;
        succeeded(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0).into())?;
        succeeded(libc::syscall(libc::SYS_landlock_restrict_self, set, 0))?;
        libc::close(set as i32);
    }
    Ok(())
}

/// The display's connection, moved to a number of its own: a game may read its
/// input.
fn display() -> Result<RawFd> {
    // SAFETY: it takes only numbers, and nothing here owns the new one: it's
    // left open for the game.
    let number = unsafe { libc::fcntl(0, libc::F_DUPFD, 3) };
    succeeded(number.into())?;
    Ok(number)
}

/// Where a game finds programs first: only `xdg-open`, which is this one.
const PROGRAMS: &str = "/app/libexec/game";

/// Sends `link` to Frogspawn, whose socket's path may be too long to be used as
/// it is.
fn send(link: &OsStr) -> Result<()> {
    let to = std::env::var_os("FROGSPAWN_LINKS").ok_or(ErrorKind::NotFound)?;
    let to = Path::new(&to);
    let folder = File::open(to.parent().ok_or(ErrorKind::NotFound)?)?;
    let name = to.file_name().ok_or(ErrorKind::NotFound)?;
    let to = Path::new("/proc/self/fd").join(folder.as_raw_fd().to_string());
    UnixDatagram::unbound()?.send_to(link.as_bytes(), to.join(name))?;
    Ok(())
}

fn main() {
    let mut args = std::env::args_os();
    let name = args.next().unwrap_or_default();
    if Path::new(&name).file_name() == Some("xdg-open".as_ref()) {
        if let Err(error) = send(&args.next().unwrap_or_default()) {
            eprintln!("The link couldn’t be opened: {error}");
            std::process::exit(4);
        }
        return;
    }
    let Some(program) = args.next() else {
        eprintln!("It’s frogspawn-box PROGRAM ARGS...");
        std::process::exit(2);
    };
    let display = display().unwrap_or_else(|error| {
        eprintln!("There’s no way to a display: {error}");
        std::process::exit(1);
    });
    // Linux before 6.12 can't do it: the game still starts, in its sandbox.
    if let Err(error) = give_up_abstract_sockets() {
        eprintln!("Abstract sockets stay in reach: {error}");
    }
    let seen = std::env::vars_os().filter(|(name, _)| frogspawn_box::may_see(name));
    let programs = std::env::var("PATH").unwrap_or_default();
    let error = std::process::Command::new(&program)
        .args(args)
        .env_clear()
        .envs(seen)
        .env("PATH", format!("{PROGRAMS}:{programs}"))
        .env("WAYLAND_SOCKET", display.to_string())
        .stdin(Stdio::null())
        .exec();
    eprintln!("Couldn’t start {}: {error}", program.display());
    std::process::exit(1);
}
