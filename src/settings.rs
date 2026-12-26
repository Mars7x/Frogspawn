//! What's chosen for the whole launcher.

use frogspawn_core::launch::is_player_name;
use frogspawn_core::signin::Owned;
use frogspawn_core::skins::BUILT_IN;
use frogspawn_core::store::Store;
use serde::{Deserialize, Serialize};

/// Someone who plays, and what they wear.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub name: String,
    pub skin: String,
    pub slim: bool,
    pub cape: Option<String>,
    /// Their id, if they signed in with Microsoft.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    /// The capes they own, and which of those others see.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub capes: Vec<Owned>,
}

impl Default for Account {
    fn default() -> Self {
        Account {
            name: "Player".to_owned(),
            skin: BUILT_IN[0].to_owned(),
            slim: false,
            cape: None,
            member: None,
            capes: Vec::new(),
        }
    }
}

/// Light or dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    /// As the desktop is.
    #[default]
    Desktop,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub accounts: Vec<Account>,
    /// Which of them plays.
    pub me: usize,
    /// Whether a world is backed up once it's been played.
    pub back_up: bool,
    /// How many backups each world keeps.
    pub keep: usize,
    pub look: Look,
    /// Whether a game fills the screen as it opens.
    pub full: bool,
    /// Whether the keys set in one installation are set in the others.
    pub carry: bool,
    /// The most to download, in MB a second.
    pub limit: Option<u32>,
    /// Whether snapshots are offered among the versions.
    pub snapshots: bool,
    /// Whether the desktop is told of a finished download.
    pub tell: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            accounts: Vec::new(),
            me: 0,
            back_up: true,
            keep: 10,
            look: Look::Desktop,
            full: false,
            carry: true,
            limit: None,
            snapshots: false,
            tell: true,
        }
    }
}

impl Settings {
    pub fn account(&self) -> Option<&Account> {
        self.accounts.get(self.me).or(self.accounts.first())
    }

    pub fn account_mut(&mut self) -> Option<&mut Account> {
        let at = if self.me < self.accounts.len() {
            self.me
        } else {
            0
        };
        self.accounts.get_mut(at)
    }

    /// Those kept in `store`, or the first ones where there are none. Damaged
    /// ones are put aside, for what's in them.
    pub fn read(store: &Store) -> Settings {
        let Ok(bytes) = std::fs::read(store.settings()) else {
            return Settings::default();
        };
        let mut kept: Settings = serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            log::warn!("The settings can’t be read: {error}");
            let _ = std::fs::rename(store.settings(), store.damaged_settings());
            Settings::default()
        });
        kept.accounts.retain(|one| is_player_name(&one.name));
        kept
    }

    /// As they're kept.
    pub fn written(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).expect("settings can always be written out")
    }
}
