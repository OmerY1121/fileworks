"""Compare observed desktop workflow timings, without starting a CI job."""
import argparse
import json
import re
import subprocess
from datetime import datetime
from pathlib import Path

REQUIRED = {'Validate (ubuntu-24.04)', 'Validate (windows-latest)',
            'GUI tests (ubuntu-24.04)', 'GUI tests (windows-latest)'}
INSTALLER = 'Windows x64 Installer'
BUILD = 'Windows x64 Build (unvalidated)'
PROMOTION = 'Windows x64 Installer (verified)'


def timestamp(value):
    if not isinstance(value, str):
        return None
    try:
        parsed = datetime.fromisoformat(value.replace('Z', '+00:00'))
        return parsed if parsed.tzinfo is not None else None
    except ValueError:
        return None


def interval(job):
    start, end = timestamp(job.get('started_at')), timestamp(job.get('completed_at'))
    return (start, end) if start is not None and end is not None and end >= start else None


def summarize(pages):
    if isinstance(pages, dict):
        pages = [pages]
    jobs = {}
    for page in pages:
        for job in page['jobs']:
            name = job['name']
            if name in REQUIRED | {INSTALLER, BUILD, PROMOTION}:
                if name in jobs:
                    raise ValueError(f'Duplicate job: {name}')
                jobs[name] = job
    rows = {}
    # Older runs had a serial installer job with no separate staging build.
    modern = BUILD in jobs or PROMOTION in jobs
    prerequisites = REQUIRED | ({BUILD} if modern else set())
    final_job = PROMOTION if modern else INSTALLER
    if modern and INSTALLER in jobs:
        raise ValueError('Mixed legacy and staged installer jobs')
    for name in sorted(prerequisites | {final_job}):
        job = jobs.get(name, {})
        span = interval(job) if job.get('status') == 'completed' else None
        status = job.get('conclusion') or job.get('status') or 'missing'
        duration = (span[1] - span[0]).total_seconds() if span and status != 'skipped' else None
        rows[name] = (status, duration)
    complete = all(rows[name][0] == 'success' and rows[name][1] is not None for name in prerequisites)
    critical = observed = None
    if complete and rows[final_job][0] == 'success' and rows[final_job][1] is not None:
        starts = [interval(jobs[name])[0] for name in prerequisites]
        ends = [interval(jobs[name])[1] for name in prerequisites]
        installer_start, installer_end = interval(jobs[final_job])
        if installer_start >= max(ends):
            critical = max(rows[name][1] for name in prerequisites) + rows[final_job][1]
            observed = (installer_end - min(starts)).total_seconds()
    return rows, critical, observed


def fetch(repo, run, attempt):
    if not re.fullmatch(r'[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+', repo):
        raise ValueError('Expected OWNER/REPO')
    if run < 1 or attempt < 1:
        raise ValueError('Run and attempt must be positive')
    endpoint = f'repos/{repo}/actions/runs/{run}/attempts/{attempt}/jobs?per_page=100'
    result = subprocess.run(['gh', 'api', '--paginate', '--slurp', endpoint],
                            check=True, capture_output=True, text=True, timeout=60)
    return json.loads(result.stdout)


def seconds(value):
    return 'N/A' if value is None else f'{value:.0f}s'


def display(label, report):
    rows, critical, observed = report
    print(f'\n=== {label} ===')
    for name, (status, duration) in rows.items():
        print(f'{name:<32} {status:<12} {seconds(duration):>8}')
    print('Critical path estimate (max prerequisite + final job):', seconds(critical))
    print('Observed elapsed (first job start to installer end):', seconds(observed))


def compare(baseline, current):
    if not baseline[2] or current[2] is None:
        return "Comparison unavailable: incomplete or failed workflow"
    before, after = baseline[0], current[0]
    lines = [f"Observed elapsed change: {(current[2] / baseline[2] - 1) * 100:+.1f}%"]
    for name in sorted(before.keys() & after.keys()):
        lines.append(f"{name}: {after[name][1] - before[name][1]:+.0f}s")
    if before.keys() == after.keys():
        delta = sum(after[name][1] - before[name][1] for name in before)
        lines.append(f"Total job time change (parallel jobs included): {delta:+.0f}s")
    return "\n".join(lines)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('run', type=int, nargs='?')
    parser.add_argument('--repo', default='OmerY1121/fileworks')
    parser.add_argument('--attempt', type=int, default=1)
    parser.add_argument('--baseline', type=int)
    parser.add_argument('--baseline-attempt', type=int, default=1)
    parser.add_argument('--json', type=Path, help='Read saved jobs JSON instead of calling gh')
    args = parser.parse_args()
    if (args.run is None) == (args.json is None):
        parser.error('Provide either a run ID or --json')
    try:
        current = summarize(json.loads(args.json.read_text(encoding='utf-8')) if args.json else fetch(args.repo, args.run, args.attempt))
        display('Current', current)
        if args.baseline is not None:
            baseline = summarize(fetch(args.repo, args.baseline, args.baseline_attempt))
            display('Baseline', baseline)
            print(compare(baseline, current))
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as error:
        parser.exit(1, f'Unable to read workflow timings: {error}\n')
