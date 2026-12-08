import hashlib
import struct
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from check_release_version import ROOT, verify as verify_version
from ci_timings import REQUIRED, INSTALLER, BUILD, PROMOTION, summarize, fetch
from verify_windows_artifacts import APP, EXPLORER, MANIFEST, verify
from test_reporting import emit_unittest


def executable(machine):
    dos = bytearray(64)
    dos[:2] = b'MZ'
    struct.pack_into('<I', dos, 60, 64)
    return bytes(dos) + b'PE\0\0' + struct.pack('<H', machine) + bytes(18)


class ArtifactsTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / APP).write_bytes(executable(0x8664))
        (self.root / 'FileWorks setup.exe').write_bytes(executable(0x14c))
        (self.root / EXPLORER).write_text('Write-Output hello', encoding='utf-8')
        self.manifest()

    def manifest(self):
        lines = [f'{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}'
                 for p in sorted(self.root.iterdir()) if p.name != MANIFEST]
        (self.root / MANIFEST).write_text('\n'.join(lines) + '\n', encoding='utf-8')

    def test_valid_x64_app_x86_bootstrap(self):
        self.assertEqual(len(verify(self.root)), 3)

    def test_tampered_payload(self):
        (self.root / APP).write_bytes(executable(0x8664) + b'extra')
        with self.assertRaisesRegex(ValueError, 'checksum mismatch'):
            verify(self.root)

    def test_missing_installer(self):
        (self.root / 'FileWorks setup.exe').unlink()
        self.manifest()
        with self.assertRaisesRegex(ValueError, 'installer'):
            verify(self.root)

    def test_extra_file(self):
        (self.root / 'extra.exe').write_bytes(executable(0x14c))
        with self.assertRaisesRegex(ValueError, 'coverage'):
            verify(self.root)

    def test_duplicate_checksum(self):
        path = self.root / MANIFEST
        path.write_text(path.read_text() * 2, encoding='utf-8')
        with self.assertRaisesRegex(ValueError, 'duplicate'):
            verify(self.root)

    def test_wrong_application_architecture(self):
        (self.root / APP).write_bytes(executable(0x14c))
        self.manifest()
        with self.assertRaisesRegex(ValueError, 'not an x64'):
            verify(self.root)

    def test_invalid_pe_offset(self):
        payload = bytearray(executable(0x8664))
        struct.pack_into('<I', payload, 60, 2**32 - 1)
        (self.root / APP).write_bytes(payload)
        self.manifest()
        with self.assertRaisesRegex(ValueError, 'PE offset'):
            verify(self.root)


class ReleaseVersionTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        for name in ('VERSION', 'Cargo.toml', 'Cargo.lock', 'README.md', 'CHANGELOG.md',
                     'desktop/src-tauri/Cargo.toml', 'desktop/src-tauri/Cargo.lock',
                     'desktop/src-tauri/tauri.conf.json', 'desktop/ui/index.html',
                     'desktop/gui-tests/workspace-mock.cjs'):
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / name, path)
        self.version = (self.root / 'VERSION').read_text().strip()

    def replace(self, name, old, new):
        path = self.root / name
        text = path.read_text(encoding='utf-8')
        self.assertIn(old, text)
        path.write_text(text.replace(old, new, 1), encoding='utf-8')

    def test_current_source_versions_match(self):
        self.assertEqual(verify_version(ROOT), self.version)
        self.assertEqual(verify_version(self.root), self.version)

    def test_root_manifest_mismatch(self):
        self.replace('Cargo.toml', f'version = "{self.version}"', 'version = "99.0.0"')
        with self.assertRaisesRegex(ValueError, 'Cargo.toml'):
            verify_version(self.root)

    def test_desktop_lock_core_mismatch(self):
        self.replace('desktop/src-tauri/Cargo.lock',
                     f'name = "fileworks"\nversion = "{self.version}"',
                     'name = "fileworks"\nversion = "99.0.0"')
        with self.assertRaisesRegex(ValueError, 'Cargo.lock: fileworks'):
            verify_version(self.root)

    def test_tauri_mismatch(self):
        self.replace('desktop/src-tauri/tauri.conf.json', f'"version": "{self.version}"',
                     '"version": "99.0.0"')
        with self.assertRaisesRegex(ValueError, 'Tauri version'):
            verify_version(self.root)

    def test_frontend_mismatch(self):
        self.replace('desktop/ui/index.html', f'<p>Version {self.version}</p>',
                     '<p>Version 99.0.0</p>')
        with self.assertRaisesRegex(ValueError, 'about version'):
            verify_version(self.root)

    def test_latest_changelog_mismatch(self):
        self.replace('CHANGELOG.md', f'## {self.version}', '## 99.0.0')
        with self.assertRaisesRegex(ValueError, 'latest changelog heading'):
            verify_version(self.root)


def job(name, start, end, conclusion='success'):
    return dict(name=name, status='completed', conclusion=conclusion,
                started_at=f'2026-01-01T00:{start:02d}:00Z',
                completed_at=f'2026-01-01T00:{end:02d}:00Z')


def jobs():
    return [job(name, i, i + 5) for i, name in enumerate(sorted(REQUIRED))] + [job(INSTALLER, 10, 20)]


class TimingTests(unittest.TestCase):
    def test_parallel_jobs_not_summed(self):
        rows, critical, observed = summarize({'jobs': jobs()})
        self.assertEqual(len(rows), 5)
        self.assertEqual((critical, observed), (900, 1200))

    def test_parallel_build_and_promotion(self):
        data = jobs()[:-1] + [job(BUILD, 0, 9), job(PROMOTION, 10, 11)]
        rows, critical, observed = summarize({'jobs': data})
        self.assertEqual(len(rows), 6)
        self.assertEqual((critical, observed), (600, 660))

    def test_failed_staging_build_blocks_comparison(self):
        data = jobs()[:-1] + [job(BUILD, 0, 9, 'failure'), job(PROMOTION, 10, 11)]
        self.assertEqual(summarize({'jobs': data})[1:], (None, None))

    def test_promotion_cannot_overlap_prerequisites(self):
        data = jobs()[:-1] + [job(BUILD, 0, 15), job(PROMOTION, 10, 11)]
        self.assertEqual(summarize({'jobs': data})[1:], (None, None))

    def test_duplicate_staging_job_rejected(self):
        data = jobs()[:-1] + [job(BUILD, 0, 9), job(BUILD, 0, 9), job(PROMOTION, 10, 11)]
        with self.assertRaisesRegex(ValueError, 'Duplicate job'):
            summarize({'jobs': data})

    def test_missing_staging_job_not_legacy(self):
        data = jobs()[:-1] + [job(PROMOTION, 10, 11)]
        rows, critical, observed = summarize({'jobs': data})
        self.assertEqual(rows[BUILD], ('missing', None))
        self.assertEqual((critical, observed), (None, None))

    def test_mixed_workflow_layout_rejected(self):
        data = jobs() + [job(PROMOTION, 10, 11)]
        with self.assertRaisesRegex(ValueError, 'Mixed legacy'):
            summarize({'jobs': data})

    def test_pagination(self):
        data = jobs()
        self.assertEqual(summarize([{'jobs': data[:2]}, {'jobs': data[2:]}]), summarize({'jobs': data}))

    def test_partial_rerun(self):
        rows, critical, observed = summarize({'jobs': jobs()[1:]})
        self.assertIn(('missing', None), rows.values())
        self.assertIsNone(critical)
        self.assertIsNone(observed)

    def test_failed_job(self):
        data = jobs()
        data[0]['conclusion'] = 'failure'
        self.assertEqual(summarize({'jobs': data})[1:], (None, None))

    def test_skipped_installer(self):
        data = jobs()
        data[-1]['conclusion'] = 'skipped'
        rows, critical, observed = summarize({'jobs': data})
        self.assertEqual(rows[INSTALLER], ('skipped', None))
        self.assertEqual((critical, observed), (None, None))

    def test_bad_timestamp(self):
        data = jobs()
        data[0]['completed_at'] = 'invalid'
        self.assertEqual(summarize({'jobs': data})[1:], (None, None))

    def test_api_attempt_explicit(self):
        with patch('ci_timings.subprocess.run') as run:
            run.return_value.stdout = '[{"jobs": []}]'
            self.assertEqual(fetch('owner/repo', 123, 2), [{'jobs': []}])
            self.assertEqual(run.call_args.args[0], ['gh', 'api', '--paginate', '--slurp',
                'repos/owner/repo/actions/runs/123/attempts/2/jobs?per_page=100'])
            self.assertTrue(run.call_args.kwargs['check'])


if __name__ == '__main__':
    suite = unittest.defaultTestLoader.loadTestsFromModule(__import__(__name__))
    result = unittest.TextTestRunner(verbosity=2).run(suite)
    emit_unittest(result)
    raise SystemExit(0 if result.wasSuccessful() else 1)
