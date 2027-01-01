//! The stage a game plays on: a small Wayland server for one full-window
//! program. It takes the game's pictures as they are on the graphics card and
//! passes on the keyboard and mouse. The game knows no other display.
//!
//! [`Desktop::read`] asks the real desktop for its keyboard layout and the
//! kinds of picture its graphics take, and [`Stage::open`] starts the server
//! on a thread of its own.

mod desktop;
mod server;

pub use desktop::Desktop;
pub use server::{Mode, Stage};

use std::os::fd::OwnedFd;
use std::sync::Arc;

/// What the window tells the game.
#[derive(Debug)]
pub enum Input {
    /// The available room or display refresh rate changed.
    Mode(Mode),
    /// Whether the keyboard is the game's.
    Focus(bool),
    /// A key by its Linux number.
    Key(u32, bool),
    /// Modifiers as XKB's masks, and which of the keyboard's layouts is used.
    Modifiers {
        held: u32,
        latched: u32,
        locked: u32,
        layout: u32,
    },
    /// Where the pointer is, in pixels.
    Motion(f64, f64),
    /// How far a held pointer went, as the desktop's pointer speed has it and
    /// as the mouse itself says.
    Turn { by: (f64, f64), raw: (f64, f64) },
    /// A mouse button by its Linux number.
    Button(u32, bool),
    /// How many of a wheel's steps, right and down: parts of one from a
    /// touchpad.
    Scroll { by: (f64, f64), wheel: bool },
    /// This picture is on screen.
    Drawn(u64),
    /// This one never will be, as a newer one came before it was drawn.
    Unseen(u64),
    /// What to paste, just before the key that does: the game can't read the
    /// clipboard on its own.
    Paste(String),
    /// The game's own window is asked to close.
    Close,
}

/// What the game tells the window.
#[derive(Debug)]
pub enum Event {
    Picture(Picture),
    /// Whether the game shows a pointer of its own, or holds it to look
    /// around.
    Pointer {
        hidden: bool,
        locked: bool,
    },
    /// What it copied.
    Copied(String),
    /// Whether it wants the whole screen.
    Fill(bool),
    /// Whether it has stopped answering, for a good while.
    Frozen(bool),
    /// The game's last connection closed.
    Gone,
}

/// A picture the game finished, still on the graphics card.
#[derive(Clone, Debug)]
pub struct Picture {
    /// Counts up, for [`Input::Drawn`].
    pub number: u64,
    pub buffer: Buffer,
    /// Upgrade while the desktop compositor has the picture. A weak handle
    /// alone never stops the game from recycling an unseen buffer.
    pub presentation: std::sync::Weak<dyn Send + Sync>,
}

#[derive(Clone, Debug)]
pub struct Buffer {
    pub fd: Arc<OwnedFd>,
    /// The same for the same memory.
    pub key: u64,
    pub width: u32,
    pub height: u32,
    /// Bytes a row.
    pub stride: u32,
    pub offset: u32,
    pub modifier: u64,
}
