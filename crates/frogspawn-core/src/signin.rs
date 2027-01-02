//! Signing in with a Microsoft account that owns the game.
//!
//! The player enters a short code on Microsoft's own page: no password ever
//! comes near Frogspawn. What comes back is changed for a pass to Xbox, that
//! for one to Minecraft, and with it Mojang says who they are.
//!
//! What's kept is only what gets a new pass without asking again. It's in a
//! file of its own that no other user can read, and the games' sandboxes
//! never see.

use crate::fetch::Progress;
use crate::installation::now;
use crate::launch::{Player, is_player_name};
use crate::store::{Store, write};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// Who Frogspawn is to Microsoft: not a secret.
const CLIENT: &str = "79e2f26c-99a9-47fa-aabe-87a2259be78e";

const SCOPE: &str = "XboxLive.signin offline_access";
/// Longer than any answer is.
const LIMIT: u64 = 1 << 20;
/// A pass this near its end is changed for a new one.
const SOON: u64 = 10 * 60;

/// Why someone isn't signed in, in words to show.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("That account doesn’t own Minecraft: Java Edition.")]
    NotOwned,
    #[error("Choose your player name on minecraft.net first.")]
    NoName,
    #[error("That account has no Xbox profile yet. Make one on xbox.com, then try again.")]
    NoXbox,
    #[error("That account belongs to a child. An adult has to add it to their Microsoft family.")]
    Child,
    #[error("Xbox needs to check that account’s age. Sign in on xbox.com, then try again.")]
    Age,
    #[error("Xbox isn’t available in that account’s country.")]
    Country,
    #[error("The code wasn’t used in time.")]
    TooLate,
    #[error("Signing in was turned down on Microsoft’s page.")]
    Declined,
    /// What was kept doesn't work any more.
    #[error("Microsoft signed you out.")]
    SignedOut,
    #[error("Mojang hasn’t approved Frogspawn for signing in yet.")]
    NotReady,
    #[error("Mojang only lets it change so often. Try again in a minute.")]
    TooOften,
    #[error("There’s no internet connection, or Microsoft isn’t answering.")]
    Offline,
    #[error("Microsoft’s answer wasn’t one Frogspawn knows.")]
    Unknown(String),
    #[error("Stopped")]
    Stopped,
}

type Result<T> = std::result::Result<T, Refused>;

/// The code to enter, and the page to enter it on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    pub code: String,
    pub page: String,
    device: String,
    every: Duration,
    lasts: Duration,
}

/// Someone who has signed in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: String,
    pub name: String,
    /// What they wear, as Mojang has it.
    pub skin: Option<Worn>,
    /// The capes they own.
    pub capes: Vec<Owned>,
}

/// A cape someone owns, which others can see on them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owned {
    pub id: String,
    pub name: String,
    /// Its picture's name among the game's textures.
    pub picture: String,
    /// Whether it's the one others see.
    pub worn: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worn {
    pub url: String,
    pub slim: bool,
}

/// What's kept of one, by their id.
#[derive(Clone, Serialize, Deserialize)]
struct Pass {
    /// What gets the next one.
    refresh: String,
    /// What the game is given, and when it ends.
    token: String,
    until: u64,
}

struct Places {
    client: String,
    code: String,
    token: String,
    xbox: String,
    xsts: String,
    /// Mojang's, before each path.
    game: String,
}

/// Signs people in.
pub struct Door {
    places: Places,
    agent: ureq::Agent,
}

impl Door {
    pub fn open() -> Door {
        let microsoft = "https://login.microsoftonline.com/consumers/oauth2/v2.0";
        let places = Places {
            client: CLIENT.to_owned(),
            code: format!("{microsoft}/devicecode"),
            token: format!("{microsoft}/token"),
            xbox: "https://user.auth.xboxlive.com/user/authenticate".to_owned(),
            xsts: "https://xsts.auth.xboxlive.com/xsts/authorize".to_owned(),
            game: "https://api.minecraftservices.com".to_owned(),
        };
        Door::with(places, true)
    }

    /// One where `place` answers for everyone.
    #[cfg(test)]
    fn at(place: &str, secure: bool) -> Door {
        let places = Places {
            client: "pretend".to_owned(),
            code: format!("{place}/code"),
            token: format!("{place}/token"),
            xbox: format!("{place}/xbox"),
            xsts: format!("{place}/xsts"),
            game: place.to_owned(),
        };
        Door::with(places, secure)
    }

    fn with(places: Places, secure: bool) -> Door {
        let agent = ureq::Agent::config_builder()
            .https_only(secure)
            // Nothing that's said here is meant for anyone else.
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent(concat!("Frogspawn/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Door { places, agent }
    }

    /// Asks for a code to enter.
    pub fn ask(&self) -> Result<Code> {
        let form = [("client_id", &*self.places.client), ("scope", SCOPE)];
        let (status, said) = self.form(&self.places.code, &form)?;
        let words = |key: &str| said[key].as_str().map(str::to_owned);
        let code = (|| {
            Some(Code {
                code: words("user_code")?,
                page: words("verification_uri").filter(|page| page.starts_with("https://"))?,
                device: words("device_code")?,
                every: Duration::from_secs(said["interval"].as_u64().unwrap_or(5).clamp(1, 60)),
                lasts: Duration::from_secs(said["expires_in"].as_u64().unwrap_or(900)),
            })
        })();
        code.ok_or_else(|| unknown("the code", status, &said))
    }

    /// Waits for `code` to be entered, or for `progress` to be stopped, and
    /// keeps what it brings. `entered` hears when it has been.
    pub fn wait(
        &self,
        store: &Store,
        code: &Code,
        progress: &Progress,
        entered: impl FnOnce(),
    ) -> Result<Member> {
        let form = [
            ("client_id", &*self.places.client),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("device_code", &code.device),
        ];
        let mut every = code.every;
        let mut waited = Duration::ZERO;
        let (token, refresh) = loop {
            rest(every, progress)?;
            waited += every;
            if waited > code.lasts {
                return Err(Refused::TooLate);
            }
            match self.token(&form) {
                Ok(tokens) => break tokens,
                Err(Waiting::Yet) => {}
                Err(Waiting::Slower) => every += Duration::from_secs(5),
                // It may be back by the next time.
                Err(Waiting::No(Refused::Offline)) => {}
                Err(Waiting::No(why)) => return Err(why),
            }
        };
        entered();
        let (pass, member) = self.enter(&token, refresh)?;
        progress.check().map_err(|_| Refused::Stopped)?;
        keep(store, &member.id, Some(pass))?;
        remember_ownership(store)?;
        Ok(member)
    }

    /// `member`, ready to play: with a new pass if the last is over. Without
    /// internet it's the last one, which still opens their own worlds. Someone
    /// who never signed in has none, and doesn't play.
    pub fn player(&self, store: &Store, member: &Member) -> Result<Player> {
        let mut pass = read_passes(store)?
            .remove(&member.id)
            .ok_or(Refused::SignedOut)?;
        let mut name = member.name.clone();
        if pass.until < now() + SOON {
            // A background wardrobe check and Play can need the same renewal.
            // Re-read after waiting so a rotating pass is only used once.
            static RENEW: Mutex<()> = Mutex::new(());
            let _renew = RENEW.lock().unwrap_or_else(PoisonError::into_inner);
            pass = read_passes(store)?
                .remove(&member.id)
                .ok_or(Refused::SignedOut)?;
            if pass.until >= now() + SOON {
                return Ok(Player {
                    name,
                    id: member.id.clone(),
                    token: pass.token,
                });
            }
            let form = [
                ("client_id", &*self.places.client),
                ("grant_type", "refresh_token"),
                ("refresh_token", &pass.refresh),
                ("scope", SCOPE),
            ];
            let entered = self.token(&form).map_err(|why| match why {
                Waiting::No(why) => why,
                _ => Refused::SignedOut,
            });
            let entered = entered.and_then(|(token, refresh)| self.enter(&token, refresh));
            let (new, who) = match entered {
                Err(Refused::Offline) => {
                    return Ok(Player {
                        name,
                        id: member.id.clone(),
                        token: pass.token,
                    });
                }
                entered => entered?,
            };
            if who.id != member.id {
                return Err(Refused::SignedOut);
            }
            // They may have changed it.
            name = who.name;
            pass = new;
            keep(store, &member.id, Some(pass.clone()))?;
        }
        Ok(Player {
            name,
            id: member.id.clone(),
            token: pass.token,
        })
    }

    /// The current collection, including awards since the last sign-in.
    pub fn capes(&self, store: &Store, member: &Member) -> Result<Vec<Owned>> {
        let player = self.player(store, member)?;
        let (status, who) = self.get("/minecraft/profile", &player.token)?;
        if status != 200 || who["id"].as_str() != Some(member.id.as_str()) {
            return Err(Refused::Offline);
        }
        let rows = who["capes"].as_array().ok_or(Refused::Offline)?;
        let capes = owned(&who);
        if rows.len() != capes.len() {
            return Err(Refused::Offline);
        }
        Ok(capes)
    }

    /// Has everyone see `picture`, a PNG, as `member`'s skin.
    pub fn wear_skin(
        &self,
        store: &Store,
        member: &Member,
        picture: &[u8],
        slim: bool,
    ) -> Result<()> {
        let player = self.player(store, member)?;
        const EDGE: &str = "frogspawn-7f2c1e90b4d8";
        let arms = if slim { "slim" } else { "classic" };
        let mut form = format!(
            "--{EDGE}\r\nContent-Disposition: form-data; name=\"variant\"\r\n\r\n{arms}\r\n\
             --{EDGE}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"skin.png\"\r\n\
             Content-Type: image/png\r\n\r\n"
        )
        .into_bytes();
        form.extend_from_slice(picture);
        form.extend_from_slice(format!("\r\n--{EDGE}--\r\n").as_bytes());
        let request = self
            .agent
            .post(format!("{}/minecraft/profile/skins", self.places.game))
            .content_type(format!("multipart/form-data; boundary={EDGE}"))
            .header("Authorization", format!("Bearer {}", player.token));
        changed("the skin", heard(request.send(&form[..]))?)
    }

    /// Has everyone see the cape `member` owns by this id, or none.
    pub fn wear_cape(&self, store: &Store, member: &Member, cape: Option<&str>) -> Result<()> {
        let player = self.player(store, member)?;
        let url = format!("{}/minecraft/profile/capes/active", self.places.game);
        let key = format!("Bearer {}", player.token);
        let answer = match cape {
            Some(id) => self
                .agent
                .put(url)
                .content_type("application/json")
                .header("Authorization", key)
                .send(json!({ "capeId": id }).to_string()),
            None => self.agent.delete(url).header("Authorization", key).call(),
        };
        changed("the cape", heard(answer)?)
    }

    fn token(&self, form: &[(&str, &str)]) -> std::result::Result<(String, String), Waiting> {
        let (status, said) = self.form(&self.places.token, form).map_err(Waiting::No)?;
        let words = |key: &str| said[key].as_str().map(str::to_owned);
        if let (Some(token), Some(refresh)) = (words("access_token"), words("refresh_token")) {
            return Ok((token, refresh));
        }
        Err(match said["error"].as_str() {
            Some("authorization_pending") => Waiting::Yet,
            Some("slow_down") => Waiting::Slower,
            Some("authorization_declined" | "access_denied") => Waiting::No(Refused::Declined),
            Some("expired_token") => Waiting::No(Refused::TooLate),
            Some("invalid_grant") => Waiting::No(Refused::SignedOut),
            _ => Waiting::No(unknown("the token", status, &said)),
        })
    }

    /// From Microsoft to Xbox, to Minecraft, to who they are.
    fn enter(&self, token: &str, refresh: String) -> Result<(Pass, Member)> {
        let asked = json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={token}"),
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT",
        });
        let (status, xbox) = self.json(&self.places.xbox, &asked)?;
        let ticket = xbox["Token"].as_str();
        let ticket = ticket.ok_or_else(|| unknown("Xbox", status, &xbox))?;
        let asked = json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [ticket] },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT",
        });
        let (status, xsts) = self.json(&self.places.xsts, &asked)?;
        let user = xsts["DisplayClaims"]["xui"][0]["uhs"].as_str();
        let (Some(ticket), Some(user)) = (xsts["Token"].as_str(), user) else {
            return Err(match xsts["XErr"].as_u64() {
                Some(2_148_916_233) => Refused::NoXbox,
                Some(2_148_916_235) => Refused::Country,
                Some(2_148_916_236 | 2_148_916_237) => Refused::Age,
                Some(2_148_916_238) => Refused::Child,
                _ => unknown("Xbox’s pass", status, &xsts),
            });
        };
        let asked = json!({ "identityToken": format!("XBL3.0 x={user};{ticket}") });
        let path = format!("{}/authentication/login_with_xbox", self.places.game);
        let (status, game) = self.json(&path, &asked)?;
        let Some(token) = game["access_token"].as_str() else {
            return Err(match status {
                // An app Mojang hasn't let in.
                403 => Refused::NotReady,
                _ => unknown("Minecraft’s pass", status, &game),
            });
        };
        let pass = Pass {
            refresh,
            token: token.to_owned(),
            until: now() + game["expires_in"].as_u64().unwrap_or(0),
        };
        let (status, who) = self.get("/minecraft/profile", token)?;
        let member = (|| {
            let id = who["id"].as_str()?;
            let name = who["name"].as_str()?;
            let plain = id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
            (plain && is_player_name(name)).then(|| Member {
                id: id.to_owned(),
                name: name.to_owned(),
                skin: worn(&who),
                capes: owned(&who),
            })
        })();
        if let Some(member) = member {
            return Ok((pass, member));
        }
        if status != 404 {
            return Err(unknown("the player", status, &who));
        }
        let (_, owns) = self.get("/entitlements/mcstore", token)?;
        let owns = owns["items"].as_array().is_some_and(|items| {
            let mut names = items.iter().filter_map(|item| item["name"].as_str());
            names.any(|name| matches!(name, "game_minecraft" | "product_minecraft"))
        });
        Err(match owns {
            true => Refused::NoName,
            false => Refused::NotOwned,
        })
    }

    fn form(&self, url: &str, form: &[(&str, &str)]) -> Result<(u16, Value)> {
        now_or_later(self.agent.post(url).send_form(form.iter().copied()))
    }

    fn json(&self, url: &str, asked: &Value) -> Result<(u16, Value)> {
        let request = self.agent.post(url).content_type("application/json");
        now_or_later(
            request
                .header("Accept", "application/json")
                .send(asked.to_string()),
        )
    }

    fn get(&self, path: &str, token: &str) -> Result<(u16, Value)> {
        // Capes can be awarded between launches while a pass is still valid.
        // Revalidate profile data independently of the immutable texture cache.
        let request = self
            .agent
            .get(format!("{}{path}", self.places.game))
            .header("Cache-Control", "no-cache");
        now_or_later(
            request
                .header("Authorization", format!("Bearer {token}"))
                .call(),
        )
    }
}

enum Waiting {
    Yet,
    Slower,
    No(Refused),
}

type Answer = std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>;

fn heard(answer: Answer) -> Result<(u16, Value)> {
    let mut answer = answer.map_err(|error| {
        log::info!("Signing in: {error}");
        Refused::Offline
    })?;
    let status = answer.status().as_u16();
    if status >= 500 {
        return Err(Refused::Offline);
    }
    let body = answer.body_mut().with_config().limit(LIMIT).read_to_vec();
    let body = body.map_err(|_| Refused::Offline)?;
    Ok((status, serde_json::from_slice(&body).unwrap_or_default()))
}

/// The same, where being told to come back later is as good as no answer: the
/// last pass still opens their own worlds.
fn now_or_later(answer: Answer) -> Result<(u16, Value)> {
    match heard(answer)? {
        (429, _) => Err(Refused::Offline),
        said => Ok(said),
    }
}

/// Says what kind of answer it was, and never what was in it but its error.
fn unknown(what: &str, status: u16, said: &Value) -> Refused {
    let error = said["error"].as_str().unwrap_or("");
    Refused::Unknown(format!("{what}: {status} {error}"))
}

/// Rests a while, unless it's stopped.
fn rest(long: Duration, progress: &Progress) -> Result<()> {
    const STEP: Duration = Duration::from_millis(100);
    let mut rested = Duration::ZERO;
    while rested < long {
        progress.check().map_err(|_| Refused::Stopped)?;
        std::thread::sleep(STEP.min(long - rested));
        rested += STEP;
    }
    progress.check().map_err(|_| Refused::Stopped)
}

fn changed(what: &str, (status, said): (u16, Value)) -> Result<()> {
    match status {
        200..=299 => Ok(()),
        401 => Err(Refused::SignedOut),
        429 => Err(Refused::TooOften),
        _ => Err(unknown(what, status, &said)),
    }
}

fn owned(who: &Value) -> Vec<Owned> {
    let capes = who["capes"].as_array().into_iter().flatten();
    let each = capes.filter_map(|cape| {
        let id = cape["id"].as_str()?.trim();
        let url = cape["url"]
            .as_str()?
            .split(['?', '#'])
            .next()?
            .trim_end_matches('/');
        let picture = url.rsplit('/').next()?;
        if id.is_empty() || !crate::skins::texture_id(picture) {
            return None;
        }
        // An award may arrive before it has a display alias. Never reject
        // the player's entire wardrobe because this cosmetic field is absent.
        let name = ["alias", "name"]
            .into_iter()
            .filter_map(|key| cape[key].as_str())
            .map(str::trim)
            .find(|s| !s.is_empty())
            .unwrap_or("Cape");
        Some(Owned {
            id: id.to_owned(),
            name: name.to_owned(),
            picture: picture.to_owned(),
            worn: cape["state"] == "ACTIVE",
        })
    });
    each.collect()
}

fn worn(who: &Value) -> Option<Worn> {
    let skins = who["skins"].as_array()?;
    let skin = skins.iter().find(|skin| skin["state"] == "ACTIVE")?;
    Some(Worn {
        // They say it without the lock, but answer with it.
        url: skin["url"].as_str()?.replacen("http://", "https://", 1),
        slim: skin["variant"] == "SLIM",
    })
}

fn passes(store: &Store) -> PathBuf {
    store.settings().with_file_name("passes.json")
}

fn read_passes(store: &Store) -> Result<BTreeMap<String, Pass>> {
    let bytes = match std::fs::read(passes(store)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(Refused::Unknown(error.to_string())),
    };
    serde_json::from_slice(&bytes)
        .map_err(|_| Refused::Unknown("Couldn’t read saved accounts".into()))
}

fn kept(store: &Store) -> BTreeMap<String, Pass> {
    read_passes(store).unwrap_or_default()
}

/// Keeps `pass` for the member called `id`, or with none forgets theirs.
fn keep(store: &Store, id: &str, pass: Option<Pass>) -> Result<()> {
    // Two may be kept at once, and neither may be lost.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = read_passes(store)?;
    match pass {
        Some(pass) => all.insert(id.to_owned(), pass),
        None => all.remove(id),
    };
    let bytes = serde_json::to_vec(&all).map_err(|e| Refused::Unknown(e.to_string()))?;
    write(&passes(store), &bytes).map_err(|e| Refused::Unknown(e.to_string()))
}

/// The local entitlement survives sign-out. It contains no login data and
/// cannot be used for any Microsoft service.
fn ownership(store: &Store) -> PathBuf {
    store.settings().with_file_name("java-ownership.json")
}

#[derive(Serialize, Deserialize)]
struct Ownership {
    verified_at: u64,
}

fn remember_ownership(store: &Store) -> Result<()> {
    let record = Ownership { verified_at: now() };
    let bytes = serde_json::to_vec(&record).map_err(|e| Refused::Unknown(e.to_string()))?;
    write(&ownership(store), &bytes).map_err(|e| Refused::Unknown(e.to_string()))
}

/// Before the separate record existed, only a successful verification
/// left a game pass. Migrate it before old sign-ins are cleaned up.
pub fn verified_here(store: &Store) -> bool {
    if std::fs::read(ownership(store))
        .ok()
        .and_then(|b| serde_json::from_slice::<Ownership>(&b).ok())
        .is_some_and(|record| record.verified_at > 0)
    {
        return true;
    }
    if !kept(store)
        .values()
        .any(|pass| !pass.token.is_empty() && !pass.refresh.is_empty())
    {
        return false;
    }
    if let Err(error) = remember_ownership(store) {
        log::warn!("Couldn’t remember ownership for offline play: {error}");
    }
    true
}

pub fn offline_player(store: &Store, name: &str) -> Result<Player> {
    if !is_player_name(name) || !verified_here(store) {
        return Err(Refused::SignedOut);
    }
    Ok(Player {
        name: name.to_owned(),
        id: offline_id(name),
        token: "0".into(),
    })
}

/// The save identity of a local player, independent of sign-in state.
pub fn offline_id(name: &str) -> String {
    // Stable, app-specific UUIDv8. Switching or renewing the saved owner
    // must not move a local player's inventory to another identity.
    let key = format!("io.github.Mars7x.Frogspawn/profile/{name}");
    use aws_lc_rs::digest::{SHA256, digest};
    let hash = digest(&SHA256, key.as_bytes());
    let mut bytes = hash.as_ref()[..16].to_vec();
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Forgets those who aren't in `ids`: they were signed out.
pub fn forget_others(store: &Store, ids: &[&str]) {
    for id in kept(store).keys() {
        if !ids.contains(&id.as_str())
            && let Err(error) = keep(store, id, None)
        {
            log::warn!("Someone’s pass wasn’t forgotten: {error:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Arc, Mutex};

    const ID: &str = "0123456789abcdef0123456789abcdef";

    /// Answers each question, in turn for those asked again, and keeps what
    /// was asked.
    fn answering(answers: &[(&'static str, u16, Value)]) -> (Door, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let place = format!("http://{}", listener.local_addr().unwrap());
        let mut answers = answers.to_vec();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let heard = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(it) = line.to_lowercase().strip_prefix("content-length:") {
                        length = it.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let path = first.split(' ').nth(1).unwrap().to_owned();
                let said = String::from_utf8_lossy(&body);
                heard.lock().unwrap().push(format!("{path} {said}"));
                let at = answers.iter().position(|(to, ..)| *to == path).unwrap();
                let again = answers.iter().filter(|(to, ..)| *to == path).count() > 1;
                let (_, status, body) = match again {
                    true => answers.remove(at),
                    false => answers[at].clone(),
                };
                let body = body.to_string();
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (Door::at(&place, false), asked)
    }

    fn good() -> Vec<(&'static str, u16, Value)> {
        let tokens = json!({ "access_token": "ms", "refresh_token": "next" });
        let user = json!({ "xui": [{ "uhs": "user" }] });
        vec![
            (
                "/code",
                200,
                json!({
                    "user_code": "K7QM4XRT", "device_code": "device", "interval": 1,
                    "verification_uri": "https://www.microsoft.com/link", "expires_in": 900,
                }),
            ),
            ("/token", 400, json!({ "error": "authorization_pending" })),
            ("/token", 200, tokens),
            ("/xbox", 200, json!({ "Token": "x", "DisplayClaims": user })),
            ("/xsts", 200, json!({ "Token": "s", "DisplayClaims": user })),
            (
                "/authentication/login_with_xbox",
                200,
                json!({ "access_token": "game", "expires_in": 86400 }),
            ),
            (
                "/minecraft/profile",
                200,
                json!({ "id": ID, "name": "Fern", "skins": [{
                    "state": "ACTIVE", "variant": "SLIM",
                    "url": "http://textures.minecraft.net/texture/a",
                }], "capes": [{
                    "id": "c1", "state": "ACTIVE", "alias": "Migrator",
                    "url": "http://textures.minecraft.net/texture/b",
                }] }),
            ),
            ("/minecraft/profile/skins", 200, json!({})),
            ("/minecraft/profile/capes/active", 200, json!({})),
        ]
    }

    fn with(path: &str, status: u16, said: Value) -> Vec<(&'static str, u16, Value)> {
        let mut all = good();
        let one = all.iter_mut().rfind(|(to, ..)| *to == path).unwrap();
        (one.1, one.2) = (status, said);
        all
    }

    fn sign_in(door: &Door, store: &Store) -> Result<Member> {
        let code = door.ask()?;
        door.wait(store, &code, &Progress::default(), || {})
    }

    #[test]
    fn unreadable_accounts_survive_an_attempt_to_update_them() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        write(&passes(&store), b"incomplete").unwrap();
        assert!(keep(&store, ID, None).is_err());
        assert_eq!(std::fs::read(passes(&store)).unwrap(), b"incomplete");
    }

    #[test]
    fn someone_signs_in_and_plays() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let (door, asked) = answering(&good());
        let member = sign_in(&door, &store).unwrap();
        assert_eq!((member.id.as_str(), member.name.as_str()), (ID, "Fern"));
        let worn = member.skin.clone().unwrap();
        assert!(worn.slim && worn.url.starts_with("https://"));
        let asked_of = |path: &str| {
            let asked = asked.lock().unwrap();
            asked.iter().filter(|one| one.starts_with(path)).count()
        };
        assert_eq!(asked_of("/token"), 2);
        assert!(
            asked
                .lock()
                .unwrap()
                .iter()
                .any(|one| one.contains("XBL3.0 x=user;s"))
        );

        // Kept where only they can read it, and good for the next game.
        let mode = std::fs::metadata(passes(&store)).unwrap().permissions();
        assert_eq!(mode.mode() & 0o077, 0);
        let player = door.player(&store, &member).unwrap();
        assert_eq!(player.token, "game");
        assert_eq!(asked_of("/token"), 2);

        let newly_owned = json!({"id": ID, "capes": [{
            "id":"winter","alias":"Winter Wings","state":"INACTIVE",
            "url":"https://textures.minecraft.net/texture/abc"
        },{
            "id":"summer","name":"Summer","url": "https://textures.minecraft.net/texture/def?version=2"
        },{
            "id":"autumn","url":"https://textures.minecraft.net/texture/abc123/"
        }]});
        let (wardrobe, _) = answering(&[
            ("/minecraft/profile", 200, newly_owned),
            ("/minecraft/profile", 200, json!({"id":ID})),
            (
                "/minecraft/profile",
                200,
                json!({"id":"someone else","capes":[]}),
            ),
        ]);
        let wings = wardrobe.capes(&store, &member).unwrap();
        assert_eq!(wings[0].name, "Winter Wings");
        assert!(!wings[0].worn);
        assert_eq!(wings[1].name, "Summer");
        assert_eq!(wings[1].picture, "def");
        assert_eq!(wings[2].name, "Cape");
        assert_eq!(wings[2].picture, "abc123");
        assert!(wardrobe.capes(&store, &member).is_err());
        assert!(wardrobe.capes(&store, &member).is_err());

        // Once it's over, a new one comes without anyone being asked.
        let mut pass = kept(&store).remove(ID).unwrap();
        pass.until = now();
        keep(&store, ID, Some(pass)).unwrap();
        door.player(&store, &member).unwrap();
        assert_eq!(asked_of("/token"), 3);
        assert!(
            asked
                .lock()
                .unwrap()
                .iter()
                .any(|one| one.contains("refresh_token=next"))
        );

        // Without internet the last one still opens their own worlds.
        let mut pass = kept(&store).remove(ID).unwrap();
        pass.until = now();
        keep(&store, ID, Some(pass)).unwrap();
        let nowhere = Door::at("http://127.0.0.1:1", false);
        assert_eq!(nowhere.player(&store, &member).unwrap().token, "game");

        assert!(ownership(&store).exists());
        std::fs::remove_file(ownership(&store)).unwrap();
        assert!(
            verified_here(&store),
            "upgrade a previously verified account"
        );
        let local = offline_player(&store, "Steve").unwrap();
        assert_eq!(local.id, "1ea6034d06ae86db8d4d66221fc2e1f4");
        assert_eq!(local.name, "Steve");
        assert_eq!(local.token, "0");
        assert_ne!(local.id, offline_player(&store, "Alex").unwrap().id);

        assert!(offline_player(&store, "../").is_err());
        assert_eq!(asked_of("/token"), 3);

        // Nobody plays who hasn't signed in, whatever their settings say.
        let nobody = Member {
            id: "f".repeat(32),
            ..member.clone()
        };
        assert_eq!(door.player(&store, &nobody), Err(Refused::SignedOut));

        forget_others(&store, &[]);
        assert!(kept(&store).is_empty());
        let reopened = Store::new(folder.path());
        assert_eq!(offline_player(&reopened, "Steve").unwrap(), local);
        let fresh = tempfile::tempdir().unwrap();
        assert_eq!(
            offline_player(&Store::new(fresh.path()), "Steve"),
            Err(Refused::SignedOut)
        );
        assert_eq!(door.player(&store, &member), Err(Refused::SignedOut));
    }

    #[test]
    fn others_see_what_they_wear() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let (door, asked) = answering(&good());
        let member = sign_in(&door, &store).unwrap();
        assert_eq!(member.capes[0].picture, "b");
        assert!(member.capes[0].worn);
        door.wear_skin(&store, &member, b"\x89PNG", true).unwrap();
        door.wear_cape(&store, &member, Some("c1")).unwrap();
        door.wear_cape(&store, &member, None).unwrap();
        let asked = asked.lock().unwrap();
        let of = |path: &str| -> Vec<&String> {
            asked.iter().filter(|one| one.starts_with(path)).collect()
        };
        let skin = of("/minecraft/profile/skins")[0];
        assert!(skin.contains("\r\n\r\nslim\r\n") && skin.contains("PNG\r\n--"));
        let capes = of("/minecraft/profile/capes/active");
        assert!(capes[0].contains(r#"{"capeId":"c1"}"#) && capes.len() == 2);
        drop(asked);

        let often = with("/minecraft/profile/skins", 429, json!({}));
        let (door, _) = answering(&often);
        let member = sign_in(&door, &store).unwrap();
        let refused = door.wear_skin(&store, &member, b"", false);
        assert_eq!(refused, Err(Refused::TooOften));
    }

    #[test]
    fn says_why_not() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let child = json!({ "XErr": 2_148_916_238_u64 });
        let declined = json!({ "error": "authorization_declined" });
        std::thread::scope(|scope| {
            for (answers, why) in [
                (with("/xsts", 401, child), Refused::Child),
                (with("/token", 400, declined), Refused::Declined),
                (
                    with("/authentication/login_with_xbox", 403, json!({})),
                    Refused::NotReady,
                ),
            ] {
                let store = &store;
                scope.spawn(move || {
                    let (door, _) = answering(&answers);
                    assert_eq!(sign_in(&door, store), Err(why));
                });
            }
            for (items, why) in [
                (json!([]), Refused::NotOwned),
                (json!([{ "name": "game_minecraft" }]), Refused::NoName),
            ] {
                let store = &store;
                scope.spawn(move || {
                    let mut answers = with("/minecraft/profile", 404, json!({}));
                    answers.push(("/entitlements/mcstore", 200, json!({ "items": items })));
                    let (door, _) = answering(&answers);
                    assert_eq!(sign_in(&door, store), Err(why));
                });
            }
        });
        assert!(kept(&store).is_empty());
    }

    #[test]
    fn stops_when_told() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let (door, _) = answering(&good());
        let code = door.ask().unwrap();
        let progress = Progress::default();
        progress
            .stop
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let ended = door.wait(&store, &code, &progress, || {});
        assert_eq!(ended, Err(Refused::Stopped));
    }
}
