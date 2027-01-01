"""Prepare a private IPA from the preview and this user's local Rust Edition data."""
import argparse
import json
import os
from pathlib import Path
from tempfile import NamedTemporaryFile
from zipfile import ZipFile, ZIP_DEFLATED

APP = 'Payload/Frogspawn.app/'
DATA = APP + 'GameData/'
VERSION = (Path(__file__).resolve().parents[2]/'data/horizon-version.txt').read_text().strip()
SHARED = Path('frogspawn/shared/horizon')/VERSION/'resources'


def installed():
    for base in (Path.home()/'.var/app/io.github.Mars7x.Frogspawn/data',
                 Path(os.getenv('XDG_DATA_HOME', Path.home()/'.local/share'))):
        if (base/SHARED/'horizon-resources.json').is_file():
            return base/SHARED
    raise FileNotFoundError('Prepare Rust Edition in Frogspawn first.')


def runtime_files(root):
    manifest = json.loads((root/'horizon-resources.json').read_bytes())
    prepared = json.loads((root/'horizon-prepare.json').read_bytes())
    if (manifest.get('minecraft'), manifest.get('schema'), prepared.get('output_version')) != (VERSION, 7, 6):
        raise ValueError('Incompatible Horizon resources')
    for name in ('items.json', 'gameplay-facts.json', 'assets/minecraft/sounds.json', 'facts.json'):
        if not (root/name).stat().st_size:
            raise ValueError(f'Empty file: {name}')
    # Only runtime content. Exclude exporter logs, classes and machine-specific caches.
    for path in sorted(root.iterdir()):
        if path.is_symlink():
            raise ValueError(f'Unexpected link: {path}')
        if path.name in ('assets', 'data', 'worldgen', 'biome-parameters'):
            for child in sorted(path.rglob('*')):
                if child.is_symlink():
                    raise ValueError(f'Unexpected link: {child}')
                if child.is_file():
                    yield child
        elif path.suffix in ('.json', '.nbt') or path.name == 'pack.png':
            yield path


def package(source, root, output):
    if output.exists():
        raise FileExistsError(output)
    files = list(runtime_files(root))
    with NamedTemporaryFile(dir=output.parent) as tmp:
        with ZipFile(source) as ipa, ZipFile(tmp, 'w', ZIP_DEFLATED, compresslevel=4) as out:
            if b'GameData' not in ipa.read(APP+'Frogspawn') or any(n.startswith(DATA) for n in ipa.namelist()):
                raise ValueError('Expected an unpersonalized preview with bundled resource support')
            for info in ipa.infolist():
                out.writestr(info, ipa.read(info))
            for file in files:
                out.write(file, DATA+file.relative_to(root).as_posix())
        tmp.flush()
        with ZipFile(tmp) as check:
            bad = check.testzip()
            if bad or len(check.namelist()) != len(set(check.namelist())):
                raise ValueError(f'Invalid archive: {bad or "duplicate path"}')
        os.link(tmp.name, output)
    print(f'{output} — {len(files)} local files. Sign for your own device before installation.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('preview', type=Path)
    parser.add_argument('--resources', type=Path)
    parser.add_argument('--output', type=Path)
    args = parser.parse_args()
    package(args.preview, args.resources or installed(),
            args.output or args.preview.with_name('FrogspawnPersonal.ipa'))
