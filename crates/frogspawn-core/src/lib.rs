//! What an installation of Minecraft is and what it needs to run: no window
//! here, and nothing that starts the game.
//!
//! - [`installation`]: the installations and where they're kept
//! - [`worlds`]: their worlds, the backups of those, and their servers
//! - [`numbers`]: how long and how far those were played
//! - [`land`]: a piece of a world, for its picture
//! - [`nbt`]: the form the game describes those in
//! - [`version`]: Mojang's description of each version
//! - [`plan`]: the files a version needs on this computer, with the libraries
//!   that have known holes swapped for fixed ones
//! - [`loader`]: Fabric, Quilt and NeoForge, which run mods
//! - [`modrinth`]: where mods are found
//! - [`mods`]: those an installation has, their updates, and the way back
//! - [`packs`]: a version, a loader and mods, all put together
//! - [`fetch`]: downloading and checking them
//! - [`java`]: the Java it runs on
//! - [`signin`]: Microsoft accounts
//! - [`prepare`]: all of that in order, with how far it has got
//! - [`launch`]: the command that starts it
//! - [`crash`]: why it stopped, as far as that can be told
//! - [`controls`]: the keys and the mouse, the same in every game
//! - [`storage`]: how large it all is, and what nothing uses any more

pub mod controls;
pub mod crash;
pub mod fetch;
pub mod guard;
pub mod installation;
pub mod java;
pub mod known;
pub mod land;
pub mod launch;
pub mod loader;
pub mod looks;
pub mod modrinth;
pub mod mods;
pub mod nbt;
pub mod numbers;
pub mod old;
pub mod packs;
pub mod pictures;
pub mod plan;
pub mod prepare;
pub mod signin;
pub mod skins;
pub mod storage;
pub mod store;
pub mod version;
pub mod worlds;

/// The kinds of computer Frogspawn runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    Aarch64,
}

impl Arch {
    /// This computer's.
    pub fn here() -> Arch {
        if cfg!(target_arch = "aarch64") {
            Arch::Aarch64
        } else {
            Arch::X86_64
        }
    }
}

/// Why the game couldn't be made ready, in words to show.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("There’s no internet connection, or the download server isn’t answering")]
    Offline,
    #[error("Java can’t be downloaded right now")]
    NoJava,
    #[error("The download server answered with error {0}")]
    Server(u16),
    #[error("A file was damaged")]
    Damaged(String),
    #[error("The disk is full")]
    Full,
    #[error("Files couldn’t be saved: {0}")]
    Disk(std::io::Error),
    #[error("Minecraft {0} isn’t available")]
    NoVersion(String),
    #[error("It needs a mod loader that Frogspawn doesn’t have")]
    NoLoader,
    #[error("It isn’t ready for {0} yet")]
    NotFor(String),
    #[error("It isn’t a mod, a resource pack or a shader")]
    NotAMod,
    #[error("There’s no world in it")]
    NotAWorld,
    #[error("A skin is a PNG picture, 64 by 64 dots")]
    NotASkin,
    #[error("A cape is a PNG picture, 64 by 32 dots")]
    NotACape,
    #[error("It isn’t an installation that was sent")]
    NotAPack,
    #[error("This version’s files aren’t in a form Frogspawn knows")]
    Unknown(String),
    #[error("Stopped")]
    Stopped,
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        if error.kind() == std::io::ErrorKind::StorageFull {
            Error::Full
        } else {
            Error::Disk(error)
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
