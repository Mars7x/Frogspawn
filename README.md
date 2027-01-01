<p align="center">
  <img src="data/icons/hicolor/scalable/apps/io.github.Mars7x.Frogspawn.svg" width="128" height="128" alt="">
</p>

<h1 align="center">Frogspawn</h1>

<p align="center">A Minecraft launcher for Linux with Java and Rust editions.</p>

![Frogspawn showing worlds and an installation to play](docs/images/frogspawn.png)

The game plays inside Frogspawn's window, and each one runs in a sandbox of its
own.

Frogspawn is written in Rust with the [Skaera](https://github.com/Mars7x/Skaera)
toolkit, and runs on Linux with Wayland.

Sign in once with a Microsoft account that owns Minecraft: Java Edition.
Even after signing out, choose **Add an offline account** in the player menu
to play under another name. Download the game and any mods before going offline.
Use the Microsoft profile for authenticated servers and online account services.

## Features

Choose Java Edition or [Rust Edition](docs/rust-edition.md) when creating an installation. Both are included in the standard Flatpak.

- Several versions side by side, each with its own worlds and settings
- Games that see only their own files, never your other files or your account
- Known holes that could let someone take over the game closed, even in old versions
- Mods, modpacks, shaders and texture packs from Modrinth
- Wayland all the way, without X11

## Install

You need:

- a Wayland desktop
- a graphics card with a Vulkan driver
- `flatpak`

Then download the file for your computer from the
[latest release](https://github.com/Mars7x/Frogspawn/releases/latest) and open it:

- `frogspawn-x86_64.flatpak` for most PCs (Intel and AMD)
- `frogspawn-aarch64.flatpak` for 64-bit ARM computers

To update, do the same with the new release.

### Build it yourself

You also need `git`. Run:

```sh
git clone https://github.com/Mars7x/Frogspawn
cd Frogspawn
flatpak remote-add --user --if-not-exists flathub \
    https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user flathub org.flatpak.Builder
flatpak run org.flatpak.Builder --user --install --force-clean \
    --disable-rofiles-fuse --install-deps-from=flathub \
    --state-dir=target/flatpak-state target/flatpak-build \
    packaging/flatpak/io.github.Mars7x.Frogspawn.yml
```

This builds Frogspawn and adds it to your app grid, for your user only. The first
time, it also downloads the build tools, so it takes a while.

To update, run `git pull`, then the last command again.

To uninstall:

```sh
flatpak uninstall io.github.Mars7x.Frogspawn
```

## Developing

See [Rust Edition](docs/rust-edition.md) for desktop Horizon builds and the iPhone preview. The same launcher runs on iPhone with Rust Edition only.

[docs/design.md](docs/design.md) says how it's put together and why.

```sh
cargo test
```

## Licence

MIT or Apache 2.0, at your choice.

Not an official Minecraft product. Not approved by or associated with Mojang or
Microsoft.
