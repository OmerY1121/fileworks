"""Append a UTC snapshot of public GitHub installer downloads. No user identifiers."""
import argparse
import csv
import datetime
import json
import re
import subprocess
from pathlib import Path

REPO = 'OmerY1121/fileworks-releases'
NAMES = ('Fileonaut-setup.exe', 'FileWorks-setup.exe')
FIELDS = ['utc', 'version', 'channel', *NAMES, 'total']


def snapshot(releases, utc):
    for release in releases:
        tag = release['tag_name']
        if release['draft'] or not re.fullmatch(r'v\d+\.\d+\.\d+(?:-[\w.-]+)?', tag):
            continue
        assets = {a['name']: a['download_count'] for a in release['assets']
                  if a['name'] in NAMES and a['state'] == 'uploaded'}
        if not assets:
            continue
        if any(type(n) is not int or n < 0 for n in assets.values()):
            raise ValueError('Invalid GitHub count')
        yield [utc, tag, 'pre-release' if release['prerelease'] else 'stable',
               *(assets.get(name, 0) for name in NAMES), sum(assets.values())]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--csv', type=Path, default=Path('downloads.csv'))
    args = parser.parse_args()
    lines = subprocess.check_output(
        ['gh', 'api', '--paginate', '--jq', '.[] | @json', f'repos/{REPO}/releases?per_page=100']).splitlines()
    utc = datetime.datetime.now(datetime.timezone.utc).isoformat(timespec='seconds')
    rows = list(snapshot((json.loads(line) for line in lines), utc))
    if not rows:
        raise SystemExit('No public installer data.')
    if args.csv.exists() and args.csv.stat().st_size:
        with args.csv.open(encoding='utf-8-sig', newline='') as stream:
            if next(csv.reader(stream)) != FIELDS:
                raise SystemExit('Unrecognized CSV header.')
    with args.csv.open('a', newline='', encoding='utf-8') as stream:
        writer = csv.writer(stream)
        if not stream.tell():
            writer.writerow(FIELDS)
        writer.writerows(rows)
    for row in rows:
        print(row[1], row[2], row[-1], 'installer downloads')


if __name__ == '__main__':
    main()
