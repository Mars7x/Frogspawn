//! Starts a program that can't reach the sockets that have no file.
//!
//! A game runs in a sandbox of its own, but one with the internet can still
//! reach the desktop's X11 socket, which is found by name and not by file. So
//! this runs inside the sandbox first: it gives up that reach for good
//! (Landlock's "abstract socket" scope), then supervises the game, which sees no
//! more of the environment than it needs.
//!
//! A game that starts `xdg-open` gets this too, by that name: it sends the link
//! to Frogspawn, as the desktop is out of reach.
//!
//! `frogspawn-box PROGRAM ARGS...`: what's open as its input is the game's only
//! way to a display.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::{AsFd, AsRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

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
    let mut game = Command::new(&program);
    game.args(args)
        .env_clear()
        .envs(seen)
        .env("PATH", format!("{PROGRAMS}:{programs}"))
        .env("WAYLAND_SOCKET", display.to_string())
        .stdin(Stdio::null());
    match run(&mut game) {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => {
            eprintln!("Couldn’t run {}: {error}", program.display());
            std::process::exit(1);
        }
    }
}

fn run(game: &mut Command) -> Result<ExitStatus> {
    // stdout carries a private connection to the launcher, not the game.
    let control = UnixStream::from(std::io::stdout().as_fd().try_clone_to_owned()?);
    game.stdout(std::io::stderr().as_fd().try_clone_to_owned()?);
    supervise(game, control, Duration::from_secs(30))
}

fn supervise(game: &mut Command, mut control: UnixStream, grace: Duration) -> Result<ExitStatus> {
    let interval = Duration::from_millis(100);
    control.set_read_timeout(Some(interval))?;
    let parent = std::process::id();
    // SAFETY: the single-threaded box only makes these Linux system calls
    // before exec. Check for parent loss between fork and setting the flag.
    unsafe {
        game.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) < 0 {
                return Err(Error::last_os_error());
            }
            if libc::getppid() as u32 != parent {
                return Err(ErrorKind::Interrupted.into());
            }
            Ok(())
        });
    }
    let mut child = game.spawn()?;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        match control.read(&mut [0]) {
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Ok(1) => break, // The player explicitly stopped a stuck game.
            _ => {
                // The launcher itself disappeared. Give Java's shutdown
                // hooks a chance to finish before stopping a hung process.
                // SAFETY: our unreaped child owns this PID until we wait.
                unsafe {
                    libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
                }
                let since = Instant::now();
                while since.elapsed() < grace {
                    if let Some(status) = child.try_wait()? {
                        return Ok(status);
                    }
                    std::thread::sleep(interval);
                }
                break;
            }
        }
    }
    child.kill()?;
    child.wait()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::fd::OwnedFd;
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn normal_exit_preserves_status() {
        let (_launcher, control) = UnixStream::pair().unwrap();
        let mut game = Command::new("/bin/sh");
        game.args(["-c", "exit 17"]);
        assert_eq!(
            supervise(&mut game, control, Duration::ZERO)
                .unwrap()
                .code(),
            Some(17)
        );
    }

    fn stop(script: &str, force: bool, grace: Duration) -> ExitStatus {
        let (mut launcher, control) = UnixStream::pair().unwrap();
        let (mut ready, report) = UnixStream::pair().unwrap();
        ready
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut game = Command::new("/bin/sh");
        game.args(["-c", script]).stdout(OwnedFd::from(report));
        let worker = std::thread::spawn(move || supervise(&mut game, control, grace).unwrap());
        ready.read_exact(&mut [0]).unwrap();
        if force {
            launcher.write_all(b"!").unwrap();
        }
        drop(launcher);
        worker.join().unwrap()
    }

    #[test]
    fn launcher_loss_allows_clean_shutdown() {
        assert_eq!(
            stop(
                "trap 'exit 23' TERM; printf r; while :; do sleep 0.05; done",
                false,
                Duration::from_secs(2)
            )
            .code(),
            Some(23)
        );
    }

    #[test]
    fn launcher_loss_reaps_stuck_game() {
        assert_eq!(
            stop(
                "trap '' TERM; printf r; exec sleep 5",
                false,
                Duration::from_millis(100)
            )
            .signal(),
            Some(libc::SIGKILL)
        );
    }

    #[test]
    fn force_stop_skips_grace_period() {
        assert_eq!(
            stop(
                "trap '' TERM; printf r; exec sleep 3",
                true,
                Duration::from_secs(6)
            )
            .signal(),
            Some(libc::SIGKILL)
        );
    }
}
