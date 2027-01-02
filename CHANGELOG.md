# Changelog

What changed in Frogspawn, newest first.

## 2027.1.2

### Changed

- Try skins and capes immediately. Frogspawn sends only the latest choice of each kind after eight seconds without another change or when you quit.

- Small Play buttons on worlds and servers now match installation buttons. The large Play button stays pill-shaped.
- Use Shift+F10 or the Menu key on a screenshot to open its actions.

- Menus and floating actions use solid backgrounds. Floating view tabs keep their blur.

### Fixed

- Newly awarded capes appear as soon as a signed-in profile refreshes, even when a texture needs another download attempt.

- Returning from the screenshot viewer keeps the last viewed picture in sight and selected for keyboard actions. Repeated zoom keys now zoom in or out in the expected direction.
- Narrow windows use consistent touch targets for launcher controls. Sign-in transitions and the skin preview follow the same animation clock.

- The installation action keeps its shape and label during transitions.
- The mod switch focus ring follows the track, and narrow layouts skip hidden Remove buttons.

- The highlight on a notification’s close button now follows the circular countdown.

## 2027.1.1

### Added

- Choose Rust Edition in New installation on both ARM64 and x86-64. The standard Flatpak includes Horizon and sets up resources on first play. Existing installations keep their worlds.

### Changed

- Menus open beside their buttons on both phones and desktops. The button stays visible while the menu is open.

## 2026.12.31

### Changed

- Screenshots stay centred at the same size as the toolbar and filmstrip fade in and out.
- Open screenshots from their thumbnails and return to the gallery with the same motion as worlds and installations.
- Scrub through previews in a centred filmstrip. The first and last pictures can sit in the middle too.
- Flick to glide through the filmstrip and press to stop. Closing starts immediately and keeps the thumbnails in place while they fade.
- Scrolling while returning to Play keeps the world picture below the header.
- Skin previews keep the same pose with parallel edges and sharper pixel detail.
- Double-tapping a screenshot zooms without switching the controls. Returning to fit after a pinch keeps the image steady.
- Moving between screenshots in a large collection no longer searches the whole list every frame.
- Tap to hide picture controls sooner. Moving the mouse brings them back.

## 2026.12.30

### Changed

- Browse screenshots in a filmstrip on desktop and phones. Tap the picture to hide the controls. Copy and Delete sit together at the top.
- Screenshots are grouped by date. Open a picture to zoom, swipe and copy. New captures show the world when it can be identified. Deleting a screenshot always asks first.
- Wide, Slim and the Elytra preview now sit below the model. Use + Add beside Skin or Cape. Right-click or hold a custom item to remove it, or press Delete on the keyboard. Undo brings it back.
- Choose a specific mod, resource pack or shader version before adding it. Install anyway lets you try a file for another Minecraft version without changing the game.
- Settings tabs sit in the title bar on desktop and stay at the bottom on phones.

### Fixed

- Header buttons keep desktop-sized mouse highlights in narrow windows.
- Skin previews show a more level face and larger, sharper thumbnails.
- Switching back to Skins reuses drawing textures to avoid a hitch as the model appears.
- Ctrl+1, Ctrl+2 and Ctrl+3 move keyboard focus directly to the selected tab, avoiding an extra redraw when the old page disappears.
- Full-window dialogs no longer leave a gap around the edges when the desktop draws the window frame.
- A single screenshot keeps its original proportions, with its details and actions together underneath. Delete now sits below the viewer. Returning to an unchanged gallery avoids an extra redraw.
- Toolbar highlights keep the same rounded corners when the window narrows or a button is pressed.
- Settings cards slide between tabs without cutting off controls at their resting edges.
- A game no longer stays running in the background if Frogspawn exits unexpectedly or you force a stuck game to stop.
- Folded Elytra meet along the spine, with mirrored edges and transparent tips. The Arms label fits beside Wide and Slim.
- A skin or cape menu no longer draws a stray trash button. Dragging across a tile and back no longer opens it.
- The account button expands into its menu in narrow windows. The scrollbar starts level with the first card.
- Switching back to a tab quickly keeps rows and tiles moving individually.
- In worlds with a single-player owner ID, opening a world with another account loads that player’s inventory, health and position while keeping builds shared.
- Skin previews keep hair and clothing on thin outer layers. Local offline games can wear the selected skin using a temporary resource pack.
- World previews and progress follow the selected player. Players still share their builds.
- Cancel stays readable on the loading picture. The header shadow fades as the picture expands and returns.

## 2026.12.29

The first release. It plays any version of Minecraft back to the first of 2009, with or
without mods, and each game sees only its own files.

- In a narrow window the tabs float over the page, with a translucent highlight that follows the pointer and the tab you choose.
- At phone width the top buttons sit directly on the page and light up when pressed. Menus pick up colour from the page. Switches stretch as they slide.
- System details in About includes the Skaera version when you view or copy it.
- At narrow widths, menus stay clear of Close and labels appear in sequence as the menu grows.
- Switching tabs brings rows and tiles into view in a short sequence, with each heading beside its group.
- Header shadows fade smoothly. Floating pills sit directly on the content without shading the page.
- Starting a game from a partly scrolled picture keeps the hidden part behind the header as the picture grows and shrinks.
- At phone width the menu grows from its button and folds back into it.

- Make installations of any version of Minecraft, and play them, back to the first of 2009.
- What you played last leads the page, with a world’s numbers beside it: how long you’ve
  played, how far you’ve gone, how a hardcore life ended.
- Go straight into a world or a server, from Minecraft 1.20 on.
- The game opens inside the window. Move to the top edge to save and go back to the
  launcher.
- F11 fills the screen in every version.
- Show an installation as any of Minecraft’s own blocks.
- Keys set in one installation are set in the others too, old and new.
- After signing in with a Microsoft account that owns Minecraft: Java Edition,
  add offline accounts from the player menu. Create worlds and play installed
  versions even after signing out or when Microsoft is unavailable.
- Drag the skin preview up or down to tilt it, or sideways to turn it.
- Newly awarded capes appear when Frogspawn starts or you open Skins, without signing in again.
- Choose a skin or a cape you own and everyone sees it. A cape you add from a file is yours
  alone to see, and you choose what others see instead.
- Screenshots from every installation, on a page of their own.
- Mods, modpacks, shaders and texture packs from Modrinth, with Fabric, Quilt and
  NeoForge.
- Resource packs and shaders have a tab of their own: drag the packs into order, and choose
  the shader that’s used.
- Mods that won’t work are named before you play, and can be turned off there.
- Updates are finished versions. A beta is offered only for a mod that has nothing else, or
  that you have a beta of.
- Tell me when everything works: an installation waits for all its mods to be ready for a
  version, and says so.
- Downloads, in the header while there are any: how far each has got, stop one, or try it
  again.
- A mod pack that was stopped partway goes on from there.
- Make a copy of an installation, or change a copy instead when a new version would cost
  you a mod.
- Send an installation to a friend as a file, with your worlds if you like. Other
  launchers can open it too, and when you send it again it updates theirs.
- Snapshots, behind a switch among the versions.
- Worlds are backed up after you play and before a change that could harm them. Move one to
  another installation, or save it as a file.
- Copying, moving and backing up a large world say they’re under way, and closing the window
  waits for them.
- When Minecraft stops by itself, Frogspawn says what most likely caused it and offers to
  turn that mod off, go back, or give it more memory.
- Frogspawn says so when Minecraft has frozen.
- Each game runs in a sandbox of its own, and sees only its own files.
- Libraries with a known hole that could let someone take over the game are replaced as a
  version is downloaded.
- Sound goes through PipeWire. A game can’t use the microphone or the camera
  till you let it.
- Copy and paste between Minecraft and your other apps. A game sees what you copied elsewhere
  only when you paste it.
- The mouse is held while you look around, and the screen stays on while you play.
- Settings: full screen, backups, a speed limit, and what takes up space.

### Fixed

- If a local profile can’t play, choose a saved Microsoft account to open the same
  world. The sign-in buttons are centred.

- On a touchscreen the scrollbar widens as soon as you touch it. You can drag it
  straight away, with one pulse when you take hold.

- A page scrolls as soon as you switch tabs, even while it’s sliding into place.
- Only a version number goes with your keys from one installation to another.
- A game no longer gets the address of your desktop’s session bus.
