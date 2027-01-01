# Rust Edition in Frogspawn

Choose **New installation → Rust Edition**, give it a name and choose **Create**.
Select **Play** with a Microsoft account that owns Java Edition. An offline profile
can switch to a saved Microsoft account at launch. Existing Java installations
remain Java. A Rust installation has its own worlds, settings and screenshots.
It uses Horizon for Minecraft 26.4.1. Java loaders, Java mods and Java mod packs
do not apply.

The first launch uses the existing Minecraft download cache. Frogspawn fetches
the pinned server jar and missing original libraries, then runs Horizon's
preparer with the managed Java 25 runtime. Once prepared, resources live in
`shared/horizon/26.4.1/resources`. Further launches run the preparer's check.
Cancelling stops its private process group. Choose **Play** again to retry.

## Local Flatpak build

This option is available in the local Rust Edition bundle. The standard build
remains Java-only. Build the launcher with a sibling Skaera checkout. Use a
native Linux Horizon checkout at `4e159faaf5f882b33a205a520631c2f12ee1f5d9`.
Build `horizon-game` with audio and `horizon-prepare` in release mode. Use
Horizon’s matching compiled exporters from an authorized local preparation.
The exporter directory contains `manifest.json`, `client` and `server`.
With the Cargo dependencies cached and the Freedesktop 26.08 SDK installed,
run the following from Frogspawn, substituting your paths.

```sh
packaging/flatpak/local-rust-edition.sh /path/to/horizon /path/to/exporters Frogspawn.flatpak
```

The script builds a local bundle for the host architecture with Frogspawn's
normal app ID. Installing it replaces the user build. The script itself does
not install or publish anything. It includes the Horizon programs, exporter
classes and sources, research lock and notices. Minecraft jars and prepared
assets stay on the player's device. The client receives the selected
Minecraft session through a one-use private file. The launcher keeps the
Microsoft refresh credentials outside the game sandbox.

## Maintaining one launcher

Use `src/launcher` for both layouts. The shared launcher owns the selected
installation, launch animation, return to the source card and library refresh.
Keep game hosting in `launcher/game.rs` for the Linux stage and
`launcher/ios.rs` for UIKit. The stage can close an independent process.
The embedded runtime must acknowledge cancellation before the launcher
can use its files again.

Use `src/horizon.rs` for installation defaults, launch validation, paths and
quick play. Both hosts and the personal packaging tool read the Minecraft
version from `data/horizon-version.txt`. Resource preparation on Linux and
bundle discovery on iPhone feed the same built-in skin importer.

Run `cargo test --locked --workspace` on Linux to exercise both launch argument
sets. The iPhone workflow checks the same launcher binary against the iOS SDK
before building the game. On device, check portrait and landscape, cancel
during launch, and return from a saved world.

## iPhone preview

The iPhone build runs the same Frogspawn launcher as Linux, including Play,
Screenshots, Skins and Settings. New installations use Rust Edition 26.4.1.
The first start moves the original preview’s `Rust Edition/game` folder
into the first installation if present. Each installation has separate saves.
Change the render distance in Settings.
The launcher supports portrait and landscape. The selected card expands
using the desktop loading animation before the game requests landscape.
Cancel reverses the animation during preparation. If the game already owns
the world, Frogspawn waits for Save and Quit before returning. Reduced
motion skips the expansion and its reverse.
The embedded client reports startup progress to the launcher until it presents
the first usable game frame, interactive menu or error. The iOS build applies
`packaging/ios/launch.patch` to a private copy of the pinned Horizon source.

Use the player menu to add a Microsoft account. Saved credentials use
the iOS Keychain. Frogspawn passes the game session in memory. The local
developer profile remains available for offline single-player. The game
uses the selected skin, arm model and cape as fallbacks when the player
has no resolved online textures. Java Edition is unavailable on iPhone.

Save and quit a single-player world to return to Frogspawn. Open another
world in the same installation with the same player to reuse the game.
Horizon owns one runtime per process. Quit and reopen Frogspawn to switch
installations, players, appearance or render distance after the first launch.

For device testing, play for several seconds before saving. The return
notification reports the average successful gameplay render rate and
iOS thermal state at exit. This is a local measurement of rendered frames.
It cannot establish display pacing or device temperature in degrees.

On a Mac with Xcode, the matching Horizon checkout above and a Rust toolchain
compatible with that checkout, run from the Frogspawn root:

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
packaging/ios/build.sh /path/to/horizon simulator
packaging/ios/build.sh /path/to/horizon device
```

The simulator target produces `target/ios/iphonesimulator/Frogspawn.app`.
The device target produces `target/ios/iphoneos/FrogspawnPreview.ipa`.
Its ad hoc signature must be replaced with a device signature for the app
and embedded framework before it can run on a phone.

For a private sideload, run `python3 packaging/ios/personalize.py path/to/FrogspawnPreview.ipa`
on the computer with your prepared Rust Edition installation. This discovers
the local Frogspawn resources and creates a separate `FrogspawnPersonal.ipa`.
Keep that copy private. Sign it and its framework with your sideloading tool,
install it and tap **Play**. Game data is read directly from the app bundle.
On first use, Frogspawn also tries to clone the bundled data into the app’s
private cache in the background. A compatible update without bundled data
can reuse that cache if iOS retains it. Uninstalling clears it. Existing
previews with compatible resources in Documents still work.
The app checks the resource metadata and opens
the chosen installation’s game folder. Start with a disposable world.
The developer profile has a different player ID from a signed-in profile,
so it will not automatically select that player’s inventory.

The long-term first launch should handle setup from Play, including progress,
retry and offline reuse. Horizon currently runs Java exporters and data
generation on the preparation host. A standalone phone setup needs a
compatible on-device preparation path or authorized prebuilt data.
Touch controls, backgrounding and device performance still need hardware testing.
