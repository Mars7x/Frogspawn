# How Frogspawn is put together

| Part | What it does |
| --- | --- |
| `crates/frogspawn-core` | Versions, downloads, Java, installations, and the command that starts a game |
| `crates/frogspawn-stage` | The small Wayland server a game draws to |
| `crates/frogspawn-box` | The first program in a game's sandbox. It closes the last way out, then starts Java |
| `native/glfw.c` | Stands in front of GLFW, for the few things that differ inside our window |
| `src` | The window |

The window follows [Skaera's design guidelines](https://github.com/Mars7x/Skaera/blob/main/docs/hig.md).
Only the pictures of blocks and the game's own picture are drawn by hand.
`scripts/check-nothing-custom.sh` checks that, with the tests.

## Files

All are in the app's data folder.

- `shared/` has what games have in common: libraries, sounds and pictures, and Java.
  A game can read it and never change it.
- `installations/NAME/` is one installation. `installation.json` is what it is,
  `game/` has its worlds and settings, and `log.txt` is what the game last said.
- `settings.json` is for the whole launcher.

Every download is checked against the sum its publisher gives, and comes only from
the hosts listed in `fetch.rs`.

## Sending one to a friend

The file is Modrinth's `.mrpack`, so other launchers read it: mods Modrinth has go in as
links, the rest as files, with the mods' settings from `config`. The player's own settings
(`options.txt`) stay out. `frogspawn.json` in it holds the name both sides know the
installation by; opening a file with one that's here updates that installation. A pack may
only have its files come from the four hosts Modrinth allows.

## Signing in

The player enters a short code on Microsoft's own page, so no password comes near
Frogspawn (`signin.rs`). Mojang then says who they are, or that they don't own the
game. Nobody plays without that: a game starts only with a pass from Mojang, and a
new one is asked for when it's over. Without internet the last pass still opens
worlds on this computer.

What gets the next pass is in `passes.json`, which only the user can read. A game's
sandbox can't see it.

## The sandbox

A Flatpak app is in a sandbox already. Each game gets one of its own inside it, from
the Flatpak portal:

- It can change its own installation's folder and read `shared/`. It sees no other
  installation, no settings and no account.
- It has the graphics card, sound and the internet.
- It has no display but the connection it's given to our own, so it can't see other
  windows, read the clipboard or listen to the keyboard. There is no X11.
- `frogspawn-box` uses Landlock to keep it from sockets that have no file, such as
  X11's.

Sharing sound shares the microphone too, as in every Flatpak app that plays sound.

## Libraries with security holes

Where a version's own library has a known hole that lets someone take over the game,
it's replaced with a fixed one that works the same (`plan.rs`). For a smaller hole,
a mod that needs the old library wins, and the sandbox contains it.

## The game's window

A game's pictures go from its graphics memory to the window without being copied.
LWJGL 3.3.0 to 3.3.5 are replaced with 3.3.6, whose GLFW works on Wayland.
