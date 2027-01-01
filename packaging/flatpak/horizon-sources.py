"""Regenerate the offline Flatpak inputs from a clean, pinned Horizon checkout."""
import json
from pathlib import Path
import subprocess
import sys
import tomllib

root = Path(sys.argv[1])
revision = subprocess.check_output(["git", "-C", root, "rev-parse", "HEAD"], text=True).strip()
lock = subprocess.check_output(["git", "-C", root, "show", "HEAD:Cargo.lock"])
sources = [dict(type="git", url="https://github.com/horizon-rust/horizon", commit=revision)]
for package in tomllib.loads(lock.decode())["package"]:
    if "source" not in package:
        continue
    if package["source"] != "registry+https://github.com/rust-lang/crates.io-index":
        raise ValueError(package["source"])
    name = package["name"]
    key = f"{name}-{package['version']}"
    dest = f"cargo/vendor/{key}"
    checksum = package["checksum"]
    sources.append({"type": "archive", "archive-type": "tar-gzip",
                    "url": f"https://static.crates.io/crates/{name}/{key}.crate",
                    "sha256": checksum, "dest": dest})
    sources.append({"type": "inline", "dest": dest, "dest-filename": ".cargo-checksum.json",
                    "contents": json.dumps({"package": checksum, "files": {}})})
sources.append({"type": "inline", "dest": "cargo", "dest-filename": "config.toml",
                "contents": '[source.crates-io]\nreplace-with = "vendored"\n'
                            '[source.vendored]\ndirectory = "cargo/vendor"\n'})
Path(__file__).with_name("horizon-sources.json").write_text(json.dumps(sources, indent=2) + "\n")
