"""Read-only consistency check for Fileonaut release version metadata."""
import json
import re
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def verify(root):
    def read(name):
        return (root / name).read_text(encoding='utf-8')

    version = read('VERSION').strip()
    if not re.fullmatch(r'(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)', version):
        raise ValueError('VERSION must be a numeric major.minor.patch release version')

    def require(label, actual):
        if actual != version:
            raise ValueError(f'{label}: expected {version}, got {actual!r}')

    for prefix, package in [('', 'fileonaut'), ('desktop/src-tauri/', 'fileonaut-desktop')]:
        path = prefix + 'Cargo.toml'
        manifest = tomllib.loads(read(path))['package']
        if manifest['name'] != package:
            raise ValueError(f'{path}: unexpected package name')
        require(path, manifest['version'])
        lock = prefix + 'Cargo.lock'
        entries = tomllib.loads(read(lock))['package']
        for name in ([package] if not prefix else ['fileonaut', package]):
            matches = [entry for entry in entries if entry['name'] == name and 'source' not in entry]
            if len(matches) != 1:
                raise ValueError(f'{lock}: expected exactly one local {name} package')
            require(f'{lock}: {name}', matches[0]['version'])

    require('Tauri version', json.loads(read('desktop/src-tauri/tauri.conf.json'))['version'])
    for path, pattern, label in [
        ('desktop/ui/index.html', r'<span id="version">v([^<]+)</span>', 'frontend version'),
        ('desktop/ui/index.html', r'<p>Version ([^<]+)</p>', 'about version'),
        ('desktop/gui-tests/workspace-mock.cjs', r'case "app_version":\s*return "([^"]+)";', 'GUI fixture'),
        ('README.md', r'^## Current version\s*\n\s*([^\n]+)', 'README version'),
    ]:
        matches = re.findall(pattern, read(path), re.MULTILINE)
        if len(matches) != 1:
            raise ValueError(f'{label}: missing or ambiguous version')
        require(label, matches[0].strip())
    headings = re.findall(r'^## (\S+)\s*$', read('CHANGELOG.md'), re.MULTILINE)
    require('latest changelog heading', headings[0] if headings else None)
    return version


if __name__ == '__main__':
    try:
        version = verify(ROOT)
    except (OSError, ValueError, KeyError, TypeError) as error:
        raise SystemExit(f'Release version check failed: {error}') from error
    print(f'Release version consistency: {version} (OK)')
