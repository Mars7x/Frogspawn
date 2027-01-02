# Rust Edition in Frogspawn

Choose **New installation → Rust Edition**, give it a name and choose **Create**.
Select **Play** with a Microsoft account that owns Java Edition. An offline profile
can switch to a saved Microsoft account at launch. Existing Java installations
remain Java. A Rust installation has its own worlds, settings and screenshots.
It uses Horizon for Minecraft 26.4.1. Java loaders, Java mods and Java mod packs
do not apply.

Both regular Linux Flatpaks include the [Horizon runtime](https://github.com/horizon-rust/horizon/tree/4e159faaf5f882b33a205a520631c2f12ee1f5d9)
and its resource preparer. Install the normal update over an earlier local
build to keep using the same installations.

First play uses the existing Minecraft download cache. Frogspawn downloads
missing game files, the pinned server jar and a temporary Temurin JDK 25.
Horizon compiles its Java helpers against those verified files on the device.
The temporary directory is removed after preparation. Later launches check
the resources in `shared/horizon/26.4.1/resources` and reuse them when valid.
Cancelling stops the preparer and its children. Choose Play again to retry.

## Flatpak maintenance

Follow the [normal build instructions](../README.md#build-it-yourself).
The Horizon module builds from pinned sources offline after the builder
downloads the inputs. When updating Horizon, run
`python3 packaging/flatpak/horizon-sources.py /path/to/horizon` against
the intended checkout, update the local build pin, then check
the game version and launch API. CI runs `packaging/flatpak/check-horizon.sh`
on the build directory for both architectures before exporting bundles.

For development, `local-rust-edition.sh` also accepts a prebuilt native
checkout, the matching compiled exporter directory and an output filename.
Keep game files, prepared resources and credentials out of the package.

## Launcher

The launcher handles installation selection, the launch animation and return
to the source card. The Linux stage in `src/launcher/game.rs` hosts the game.
`src/horizon.rs` handles Rust Edition installation defaults, resource preparation,
launch validation and quick play. The game version lives in `data/horizon-version.txt`.

Run `cargo test --locked --workspace` to check both editions.
