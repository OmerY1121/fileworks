"""Verify the staged Windows distribution before CI publishes it."""
import argparse
import hashlib
import re
import struct
from pathlib import Path

MANIFEST = 'SHA256SUMS.txt'
APP = 'fileonaut-desktop.exe'
EXPLORER = 'explorer-integration.ps1'


def pe_machine(path):
    with path.open('rb') as stream:
        header = stream.read(64)
        if len(header) != 64 or header[:2] != b'MZ':
            raise ValueError(f'{path.name}: invalid DOS header')
        offset = struct.unpack_from('<I', header, 60)[0]
        if offset < 64 or offset > path.stat().st_size - 24:
            raise ValueError(f'{path.name}: invalid PE offset')
        stream.seek(offset)
        pe = stream.read(24)
        if pe[:4] != b'PE\0\0' or len(pe) != 24:
            raise ValueError(f'{path.name}: invalid PE header')
        return struct.unpack_from('<H', pe, 4)[0]


def verify(root):
    entries = list(root.iterdir())
    if any(p.is_symlink() or not p.is_file() for p in entries):
        raise ValueError('Distribution must contain regular files only')
    files = {p.name: p for p in entries}
    if len({n.casefold() for n in files}) != len(files):
        raise ValueError('Case-insensitive filename collision')
    if not {APP, EXPLORER, MANIFEST} <= files.keys():
        raise ValueError('Missing application, Explorer script or checksum manifest')
    installers = set(files) - {APP, EXPLORER, MANIFEST}
    if not installers or any(not n.lower().endswith('.exe') for n in installers):
        raise ValueError('Expected one or more installer executables and no extra files')
    if files[MANIFEST].stat().st_size > 128 * 1024:
        raise ValueError('Checksum manifest is too large')
    hashes = {}
    for line in files[MANIFEST].read_text(encoding='utf-8-sig').splitlines():
        match = re.fullmatch(r'([0-9a-fA-F]{64})  ([^/\\:\x00-\x1f]+)', line)
        if not match or match[2] in hashes:
            raise ValueError('Malformed or duplicate checksum entry')
        hashes[match[2]] = match[1].lower()
    if hashes.keys() != files.keys() - {MANIFEST}:
        raise ValueError('Checksum coverage does not match staged files')
    for name, digest in sorted(hashes.items()):
        path = files[name]
        if not path.stat().st_size:
            raise ValueError(f'{name}: empty file')
        with path.open('rb') as stream:
            actual = hashlib.file_digest(stream, 'sha256').hexdigest()
        if actual != digest:
            raise ValueError(f'{name}: checksum mismatch')
    if pe_machine(files[APP]) != 0x8664:
        raise ValueError('Application is not an x64 PE executable')
    # NSIS bootstrap executable may be x86 even for an x64 payload.
    for name in installers:
        if pe_machine(files[name]) not in (0x14c, 0x8664):
            raise ValueError(f'{name}: unsupported installer PE machine')
    return sorted(hashes)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('directory', type=Path)
    args = parser.parse_args()
    try:
        names = verify(args.directory)
    except (OSError, ValueError) as error:
        parser.exit(1, f'Artifact verification failed: {error}\n')
    print(f'Artifact verification passed: {len(names)} files')
    for name in names:
        print(f'  {name}')
