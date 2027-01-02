"""Fast, dependency-free pre-publication website regression checks."""
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import urlsplit, unquote
import unittest
from download_counts import snapshot
from test_reporting import emit_unittest

ROOT = Path(__file__).resolve().parents[1] / 'website'
PAGES = ('index.html', 'features.html', 'download.html', 'changelog.html', 'docs.html')
LEGAL = ('privacy.html', 'terms.html')


class Document(HTMLParser):
    def __init__(self, path):
        super().__init__(convert_charrefs=True)
        self.tags = []
        self.feed(path.read_text(encoding='utf-8'))
        self.close()

    def handle_starttag(self, tag, attrs):
        self.tags.append((tag, dict(attrs)))

    def all(self, tag):
        return [attrs for name, attrs in self.tags if name == tag]


class WebsiteTests(unittest.TestCase):
    def setUp(self):
        self.pages = {prefix + name: Document(ROOT / prefix / name)
                      for prefix in ('', 'tr/') for name in (*PAGES, *LEGAL)}

    def test_pages_and_assets(self):
        self.assertEqual({p.name for p in ROOT.glob('*.html')}, set((*PAGES, *LEGAL)))
        self.assertTrue((ROOT / 'assets/site.css').is_file())
        self.assertEqual((ROOT / 'assets/icon.png').read_bytes()[:8], b'\x89PNG\r\n\x1a\n')

    def test_internal_links_and_fragments(self):
        archive = 'https://github.com/OmerY1121/fileworks/archive/refs/heads/main.zip'
        for name, doc in self.pages.items():
            expected = int(Path(name).name in ('index.html', 'download.html'))
            self.assertEqual(sum(a.get('href') == archive for a in doc.all('a')), expected)
            for _, attrs in doc.tags:
                for field in ('href', 'src', 'srcset'):
                    if field not in attrs:
                        continue
                    if field == 'href' and attrs[field] in (archive, 'https://apps.microsoft.com/detail/9PCJK9F7Q43Q', 'https://github.com/OmerY1121/fileworks', 'https://github.com/OmerY1121/fileworks-releases/releases/tag/v1.0.0'):
                        continue
                    u = urlsplit(attrs[field])
                    self.assertFalse(u.scheme or u.netloc or u.query)
                    target = ((ROOT / name).parent / unquote(u.path) if u.path else ROOT / name).resolve()
                    self.assertTrue(target.is_relative_to(ROOT.resolve()))
                    self.assertTrue(target.is_file(), str(target))
                    if u.fragment:
                        self.assertIn(target.relative_to(ROOT).as_posix(), self.pages)
                        self.assertIn(unquote(u.fragment), {a.get('id') for _, a in self.pages[target.relative_to(ROOT).as_posix()].tags})

    def test_navigation_and_current_page(self):
        for name, doc in self.pages.items():
            name = Path(name).name
            self.assertTrue(set(PAGES) <= {a.get('href') for a in doc.all('a')})
            self.assertTrue(set(LEGAL) <= {a.get('href') for a in doc.all('a')})
            self.assertEqual([a.get('href') for a in doc.all('a') if a.get('aria-current') == 'page'], [name] if name in PAGES else [])
            self.assertEqual(len(doc.all('nav')), 1)

    def test_accessibility_basics(self):
        for name, doc in self.pages.items():
            self.assertEqual(doc.all('html')[0].get('lang'), 'tr' if name.startswith('tr/') else 'en')
            self.assertEqual(len(doc.all('h1')), 1)
            self.assertEqual(doc.all('main')[0].get('id'), 'main')
            self.assertTrue(any(a.get('href') == '#main' for a in doc.all('a')))
            self.assertTrue(all('alt' in a for a in doc.all('img')))
            ids = [a['id'] for _, a in doc.tags if 'id' in a]
            self.assertEqual(len(ids), len(set(ids)))

    def test_metadata(self):
        for doc in self.pages.values():
            self.assertEqual(len(doc.all('title')), 1)
            meta = {a.get('name'): a.get('content') for a in doc.all('meta')}
            self.assertIn('width=device-width', meta['viewport'])
            self.assertTrue(meta['description'])
            self.assertEqual(meta['referrer'], 'no-referrer')

    def test_no_active_content_or_remote_assets(self):
        for name, doc in self.pages.items():
            self.assertFalse(any(t in {'script', 'iframe', 'object', 'embed', 'base'} for t, _ in doc.tags))
            self.assertEqual(len(doc.all('form')), int(Path(name).name in ('index.html', 'download.html')))
            self.assertFalse(any(k.startswith('on') or k == 'style' or (k == 'srcset' and v not in ('assets/bay.svg', '../assets/bay.svg')) for _, a in doc.tags for k, v in a.items()))
        css = (ROOT / 'assets/site.css').read_text(encoding='utf-8').lower()
        self.assertNotIn('@import', css)
        self.assertNotIn('url(', css)

    def test_security_policy(self):
        headers = (ROOT / '_headers').read_text(encoding='utf-8')
        for token in ("default-src 'none'", "frame-ancestors 'none'", 'nosniff', 'X-Frame-Options: DENY', 'Referrer-Policy: no-referrer'):
            self.assertIn(token, headers)
        for doc in self.pages.values():
            policies = [a.get('content', '') for a in doc.all('meta') if a.get('http-equiv') == 'Content-Security-Policy']
            self.assertEqual(len(policies), 1)
            self.assertIn("default-src 'none'", policies[0])
            self.assertNotIn('unsafe-inline', policies[0])

    def test_prepublication_download_gate(self):
        for name, doc in self.pages.items():
            if Path(name).name not in ('index.html', 'download.html'):
                continue
            self.assertFalse(any('download' in a for a in doc.all('a')))
            form, = doc.all('form')
            self.assertEqual(form.get('id'), 'release-download-form')
            self.assertNotIn('action', form)
            button, = doc.all('button')
            self.assertEqual(button.get('id'), 'release-download')
            self.assertIn('disabled', button)
            self.assertIn("form-action 'none'", (ROOT / name).read_text(encoding='utf-8'))
        self.assertIn('Disallow: /', (ROOT / 'robots.txt').read_text(encoding='utf-8'))

    def test_legal_documents_precede_terms_agreement_and_submit(self):
        for name, doc in self.pages.items():
            if Path(name).name not in ('index.html', 'download.html'):
                continue
            checkbox, = [a for a in doc.all('input') if a.get('type') == 'checkbox']
            self.assertIn('required', checkbox)
            self.assertNotIn('checked', checkbox)
            self.assertNotIn('name', checkbox)
            self.assertEqual(checkbox.get('id'), 'accept-terms')
            submit = next(i for i, (tag, a) in enumerate(doc.tags) if tag == 'form')
            for reference in ('terms.html', 'privacy.html', 'privacy.html#kvkk'):
                self.assertTrue(any(a.get('href') == reference for _, a in doc.tags[:submit]))
        for name in LEGAL:
            for prefix in ('', 'tr/'):
                doc = self.pages[prefix + name]
                self.assertEqual({s.get('lang') for s in doc.all('section') if s.get('lang')}, {'en', 'tr'})

    def test_responsive_and_theme_rules(self):
        css = ''.join((ROOT / 'assets/site.css').read_text(encoding='utf-8').split())
        for token in ('@media(max-width:720px)', 'prefers-color-scheme:dark', 'focus-visible', 'prefers-reduced-motion', 'overflow:auto'):
            self.assertIn(token, css)

    def test_development_scope_disclosure(self):
        for name, doc in self.pages.items():
            source = (ROOT / name).read_text(encoding='utf-8')
            self.assertIn('Fileonaut 1.0.0', source)
            self.assertNotIn('0.10.5', source)
        self.assertIn('preview-only', (ROOT / 'features.html').read_text(encoding='utf-8'))
        self.assertIn('0.10.4', (ROOT / 'docs.html').read_text(encoding='utf-8'))

    def test_gallery(self):
        for prefix in ('', 'tr/'):
            doc = self.pages[prefix + 'index.html']
            screens = [a for a in doc.all('input') if a.get('name') == 'screen']
            self.assertEqual([a['id'] for a in screens], ['dark', 'light', 'copy', 'rename'])
            self.assertEqual(sum('checked' in a for a in screens), 1)
            labels = {a.get('for') for a in doc.all('label')}
            self.assertTrue(all(a['id'] in labels for a in screens))

    def test_installer_totals(self):
        def asset(name, count, state='uploaded'):
            return dict(name=name, download_count=count, state=state)
        stable = dict(tag_name='v1.0.0', prerelease=False, draft=False, assets=[
            asset('Fileonaut-setup.exe', 7), asset('FileWorks-setup.exe', 2),
            asset('SHA256SUMS.txt', 51), asset('Fileonaut-update.json', 122)])
        beta = dict(stable, tag_name='v0.10.4', prerelease=True,
                    assets=[asset('FileWorks-setup.exe', 3), asset('Fileonaut-setup.exe', 1, 'new')])
        records = [dict(stable, draft=True), stable, beta, dict(stable, assets=[])]
        self.assertEqual(list(snapshot(records, 'now')), [
            ['now', 'v1.0.0', 'stable', 7, 2, 9],
            ['now', 'v0.10.4', 'pre-release', 0, 3, 3]])
        with self.assertRaises(ValueError):
            list(snapshot([dict(stable, assets=[asset('Fileonaut-setup.exe', -1)])], 'now'))


if __name__ == '__main__':
    result = unittest.TextTestRunner(verbosity=2).run(unittest.defaultTestLoader.loadTestsFromTestCase(WebsiteTests))
    emit_unittest(result)
    raise SystemExit(0 if result.wasSuccessful() else 1)
