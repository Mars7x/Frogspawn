# How Frogspawn is put together

| Part | What it does |
| --- | --- |
| `crates/frogspawn-core` | Versions, downloads, Java, installations, and the command that starts a game |
| `crates/frogspawn-stage` | The small Wayland server a game draws to |
| `crates/frogspawn-box` | The first program in a game's sandbox. It closes the last way out, then starts Java |
| `crates/frogspawn-lwjgl` | The native half of LWJGL 2, for Minecraft 1.12.2 and older |
| `native/lwjgl2` | The Java classes that go with it |
| `crates/frogspawn-glfw` | Stands in front of GLFW, for the few things that differ inside our window |
| `crates/frogspawn-sound` | Plays, records and looks for the games, with PipeWire |
| `crates/frogspawn-alsa`, `crates/frogspawn-camera` | A game's sound device and camera, which go to Frogspawn |
| `crates/frogspawn-line` | What both ends of that know |
| `crates/frogspawn-tasks` | For working on Frogspawn: compiles the Java classes, lists the Flatpak's sources |
| `src` | The window |

The window follows [Skaera's design guidelines](https://github.com/Mars7x/Skaera/blob/main/docs/hig.md).

## Where the launcher draws its own content

The launcher uses Skaera for buttons, focus rings, input labels, scroll areas,
context menus and media controls. The following exceptions cover only the content
named here. Each drawing site records its purpose for the check in `src/by_hand.rs`.

- **Game artwork** includes installation blocks and their lighting, the backgrounds
  behind them, world and server pictures, mod thumbnails and skin or cape textures.
  Skaera's PictureCard still owns each card's controls.
- **The skin preview** renders a rotating model and handles dragging that changes its
  pose. The controls around the stage are Skaera widgets.
- **The game** draws its own frames and receives game input. The launcher keeps
  window controls and prompts in Skaera.
- **Statistics** use inset tiles for numbers and illustrations. They have no actions.
  A tile that gains controls should use the corresponding Skaera group or card.
- **Virtualized pages** use `page_room` to calculate the same width for measuring
  rows and counting columns. An eased `Clamp` can change the column count before
  the rows are measured. Check both sides of a column change when resizing.

Only the large Play or Launch action over artwork uses a pill. Smaller world,
server and installation buttons use the standard compact corners. The Cancel
button shown during launch stops an operation over artwork, so it retains its
high-contrast fill. A form's Cancel belongs in the shared form header.

The screenshot gallery combines date headings, a wide lead image and rows of
thumbnails. Up and Down follow the nearest image in the next visual row, even
across a date boundary. Skaera supplies the grid, the focus ring and scroll reveal.
Source filters use wrapping buttons because installation names can be arbitrarily
long. The viewer uses Skaera picture gestures, Pager and Filmstrip. Keep file
identity, deletion and the selected installation in the launcher.

A settled viewer page updates the gallery cursor and reveals its tile behind the
viewer. A temporary filmstrip preview leaves the cursor alone. Each date group
records its scroll-relative origin and Skaera grid layout. This also locates a
tile outside the rendered rows. Use the floating tab bar’s actual clearance in
narrow windows. Only the visible image determines the target of a deletion,
which requires confirmation.

The gallery and mod browser share a labelled group of wrapping Skaera buttons.
The launcher owns the choices and their effects. Use the switcher breakpoint
for touch targets, including reserved space during loading. The skin preview
uses the split-view breakpoint to decide when to stack the columns. The stage
has a single focus target for turning with the keyboard. The preview and sign-in
transitions read Skaera’s motion clock. Service retries use their own timers.

The launcher routes shortcuts after the active control and leaves modified
keys to their owner unless the command explicitly supports those modifiers.
A game, dialog or menu can take over keyboard input. Clickable elements use the
arrow cursor. Rotation and game input can use their own cursors.

## Files

All are in the app's data folder.

- `shared/` has what games have in common: libraries, sounds and pictures, and Java.
  A game can read it and never change it.
- `installations/NAME/` is one installation. `installation.json` is what it is,
  `game/` has its worlds and settings, and `log.txt` is what the game last said.
  `deaths.json` is how its hardcore worlds ended.
- `settings.json` is for the whole launcher.
- `known/` is what was worked out from the game's own files: the blocks and
  advancements each version has, and the pictures drawn of its blocks. All of it can be
  deleted, and is made again.

A change to an installation's mods or version takes what it moves away to `changing/` in
the installation's folder, with how it all was. Once it's done, that becomes `before/`,
the way back. If `changing/` is there as Frogspawn opens, the change was cut short, and is
undone.

Every download is checked against the sum its publisher gives, and comes only from
the hosts listed in `fetch.rs`.

## Opening

The window comes with all its first page shows, and waits for nothing. What's in the
installations is read on other threads while the GPU starts, in about 3 ms. Opening one
of the game's jars takes 30 to 70 ms, so none is: what was in it is in `known/`. If
something isn't read in time, as the first time a version is there, the page comes in
once it is.

Pictures from elsewhere are read in a process of their own, which takes a moment to
start. Those Frogspawn drew itself, of worlds and blocks, are read as the app's own.

## Sending one to a friend

The file is Modrinth's `.mrpack`, so other launchers read it: mods Modrinth has go in as
links, the rest as files, with the mods' settings from `config`. The player's own settings
(`options.txt`) stay out. `frogspawn.json` in it holds the name both sides know the
installation by; opening a file with one that's here updates that installation. A pack may
only have its files come from the four hosts Modrinth allows.

## Signing in

The player enters a short code on Microsoft's own page, so no password comes near
Frogspawn (`signin.rs`). Mojang then says who they are, or that they don't own the
game. A Microsoft profile refreshes its pass when needed. Without internet
the last pass still opens worlds on this computer.

After the first successful ownership check Frogspawn remembers its date
separately from login credentials in this user's app data. This lets local
profiles keep playing after sign-out. Older installations migrate from a
saved game pass. A profile name alone never establishes ownership. Local worlds use a separate stable ID for each name.
The game receives no Microsoft credentials in this mode.

What gets the next pass is in `passes.json`, which only the user can read. A game's
sandbox can't see it.

## The sandbox

A Flatpak app is in a sandbox already. Each game gets one of its own inside it, from
the Flatpak portal:

- It can change its own installation's folder and read `shared/`. It sees no other
  installation, no settings and no account.
- It has the graphics card and the internet.
- It has no display but the connection it's given to our own, so it can't see other
  windows, read the clipboard or listen to the keyboard. There is no X11.
- It's given what's on the clipboard as Ctrl+V or Shift+Insert is pressed. What it copies
  only leaves it just after a key that copies or a click.
- What it would have the desktop open comes to Frogspawn (`links.rs`), which only opens
  pages on the web, and shows folders of that installation, right after a click.
- `frogspawn-box` uses Landlock to keep it from sockets that have no file, such as
  X11's.
- The box stays with Java until it exits. Normal Quit asks Minecraft to save and close
  through the display. If the launcher connection is lost, the box sends SIGTERM and
  allows up to 30 seconds for shutdown hooks. An explicit force stop skips that wait.

## Sound and camera

PipeWire's socket would let a game hear and see far more than itself: a Flatpak app that
says it manages sound is given everything, the camera and the screen among it. So only
Frogspawn has that socket, and a game has a line to Frogspawn (`crates/frogspawn-sound`).

- To the game the line is a sound device of ALSA's (`crates/frogspawn-alsa`), which OpenAL and
  Java both find by themselves, in every version. The two sides share memory that the game
  can't make smaller, and nothing it writes there is relied on.
- Frogspawn plays what comes with PipeWire. There's no PulseAudio anywhere.
- A game that opens the microphone hears silence, and Frogspawn asks whoever plays. Once
  allowed it hears, without starting again. The answer is kept for that installation, and
  can be changed on its page.
- The camera is the same, for mods that show whoever plays. `crates/frogspawn-camera` is loaded
  into the game and has `/dev/video0` seem to be there: black, till it's allowed. The
  picture comes through the desktop's camera portal, so the desktop's own settings for
  cameras count too, and one that only PipeWire knows how to use works as well.

## Libraries with security holes

Where a version's own library has a known hole that lets someone take over the game,
it's replaced with a fixed one that works the same (`plan.rs`). For a smaller hole,
a mod that needs the old library wins, and the sandbox contains it.

Up to 1.16.3 the game keeps its own Netty, as Mojang's check for blocked servers works
with no other. Its known holes are in parts the game doesn't use.

## The game's window

A game's pictures go from its graphics memory to the window without being copied.
LWJGL 3.3.0 to 3.3.5 are replaced with 3.3.6, whose GLFW works on Wayland.

Minecraft 1.12.2 and older use LWJGL 2, whose window needs X11 and which was never
made for ARM. Mods use its Java half, so that stays as it is but for the few classes
that make the window, in `native/lwjgl2`. Its native half is `crates/frogspawn-lwjgl`:
the same GLFW for the window, and OpenGL and OpenAL passed on as they are, from lists
of their functions. `old.rs` puts them together when such a version is made ready.

The first versions (`rd-` and `c0.`) take their size once, as they start. They're told
how much room there is then, and after that their picture is drawn larger or smaller to
fit (`nFit`). The one window is kept when a game closes and opens its own, as many do for
full screen.

Versions before 1.6 also want one of AWT's windows round theirs, and AWT needs X11
too. `native/lwjgl2/frogspawn` has an AWT whose windows are never seen. They're closed by
closing that window, or their applet: they don't look at LWJGL's.

Versions before alpha look around by hiding the pointer behind an empty one and putting it
back in the middle each time (`frogspawn.pointer`). Classic saves its level where a window
of Java's says, and only once a page that's long gone has answered: it's told there are no
levels there, and has one place for its own, `level.mine` (`frogspawn.fixed`).

The Java classes are kept compiled, in `lwjgl2.jar`, so that building Frogspawn takes
no Java. After changing one, run `cargo run -p frogspawn-tasks java JDK LWJGL`, with the
folder of a JDK 8 and `lwjgl-2.9.4-nightly-20150209.jar`.

The words a game is started with have the player's pass, and everyone who uses the
computer can see them. So they're in a file only the player can open. Java 9 and later
read it themselves. For Java 8 it's `native/start`, kept compiled in `start.jar`.

## Blocks

An installation is shown as one of the game's blocks (`src/blocks/real.rs`). Once a
version is downloaded, they're drawn from its models and textures, always as the newest
versions have them: where only old ones are here, the newest one's jar is fetched for it.
None of the game's art is in this repository. Till there's a version, Frogspawn uses its
own drawings of 165, in `data/blocks`.

An installation's card, small or large, is a plain card with its block large at the end,
running out of it (`src/launcher/stands.rs`). A soft light round the block has the
block's own colour (`src/blocks/behind.rs`), brighter where the block is dark, and paler on
a light card. The page grows out of the card, and the block goes on to the loading screen.

A small picture of a block, as in Settings, is on a square of its colour instead: deep
behind a light block and light behind a dark one, with a soft shadow under it. The colour
is as light as the whole block, with the hue of its most colourful parts. `list.tsv` has
it for the blocks there are drawings of, as measured from the game's own.

## Pictures of worlds

A world's picture is drawn from its save (`pictures/`): the land where the player was
last, the buildings and animals near it, the time and the weather. All of it is shapes
of our own, with none of Minecraft's pictures.

## The card beside what was played last

Beside what was played last is what its world says of the player (`numbers.rs` in the
core), read from the game's own count, wherever the version keeps it. Survival has the
time played, creative the blocks placed and hardcore the days survived. A server doesn't
share its numbers.

Beside an installation is its version, and how much there is in it.

The game counts which mob killed a player, but not what else did. It only says so, once,
in the log. So after a hardcore world is played, its end is looked for there, in the
game's language, and kept.

The pictures are drawn from the game's files as they're wanted, like the blocks. A mob is
shown by its spawn egg.

### Appearance sync

Apply skin, model and cape choices locally at once. Each signed-in account
has independent eight-second quiet periods for skin and cape uploads. Changing
the model replaces the pending skin. Taking a cape off replaces the pending cape.
Profile reads run independently of these deadlines. A superseded cape request
must never become the last confirmed server choice.

On normal quit, the save barrier asks each account worker to send its latest
pending choices immediately. This is best effort within the application's
shutdown timeout. Forced termination and network failures can prevent sync.

At launch and on account switches, revalidate the active Microsoft profile even
when the saved game pass is still valid. Sign-in already supplies that profile.
Publish the ownership list before fetching missing textures. A cape without a
display alias still belongs in the list. Keep the selected cape and the last
confirmed choice during an outstanding upload. A failed profile read preserves
the previous collection. A failed texture fetch leaves the new awards available
and uses the short retry interval. Texture completion only refreshes pictures
for the active account and cannot select a cape.
