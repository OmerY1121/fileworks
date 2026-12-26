"""Fast, dependency-free pre-publication website regression checks."""
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import urlsplit, unquote
import unittest
from test_reporting import emit_unittest

ROOT = Path(__file__).resolve().parents[1] / 'website'
PAGES = ('index.html', 'features.html', 'download.html', 'changelog.html', 'docs.html')
LEGAL = ('privacy.html', 'beta-terms.html')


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
        self.pages = {name: Document(ROOT / name) for name in (*PAGES, *LEGAL)}

    def test_pages_and_assets(self):
        self.assertEqual({p.name for p in ROOT.glob('*.html')}, set((*PAGES, *LEGAL)))
        self.assertTrue((ROOT / 'assets/site.css').is_file())
        self.assertEqual((ROOT / 'assets/icon.png').read_bytes()[:8], b'\x89PNG\r\n\x1a\n')

    def test_internal_links_and_fragments(self):
        for name, doc in self.pages.items():
            for _, attrs in doc.tags:
                for field in ('href', 'src'):
                    if field not in attrs:
                        continue
                    u = urlsplit(attrs[field])
                    self.assertFalse(u.scheme or u.netloc or u.query)
                    target = (ROOT / (unquote(u.path) or name)).resolve()
                    self.assertTrue(target.is_relative_to(ROOT.resolve()))
                    self.assertTrue(target.is_file(), str(target))
                    if u.fragment:
                        self.assertIn(target.name, self.pages)
                        self.assertIn(unquote(u.fragment), {a.get('id') for _, a in self.pages[target.name].tags})

    def test_navigation_and_current_page(self):
        for name, doc in self.pages.items():
            self.assertTrue(set(PAGES) <= {a.get('href') for a in doc.all('a')})
            self.assertTrue(set(LEGAL) <= {a.get('href') for a in doc.all('a')})
            self.assertEqual([a.get('href') for a in doc.all('a') if a.get('aria-current') == 'page'], [name] if name in PAGES else [])
            self.assertEqual(len(doc.all('nav')), 1)

    def test_accessibility_basics(self):
        for doc in self.pages.values():
            self.assertEqual(doc.all('html')[0].get('lang'), 'en')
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
            self.assertEqual(len(doc.all('form')), int(name == 'download.html'))
            self.assertFalse(any(k.startswith('on') or k == 'style' or k == 'srcset' for _, a in doc.tags for k in a))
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
        text = (ROOT / 'download.html').read_text(encoding='utf-8')
        self.assertIn('Public beta not available', text)
        self.assertIn('No installer or checksum is offered', text)
        self.assertFalse(any('download' in a for a in self.pages['download.html'].all('a')))
        doc = self.pages['download.html']
        form, = doc.all('form')
        self.assertEqual(form.get('id'), 'beta-download-form')
        self.assertNotIn('action', form)
        button, = doc.all('button')
        self.assertEqual(button.get('id'), 'beta-download')
        self.assertIn('disabled', button)
        self.assertIn('Disallow: /', (ROOT / 'robots.txt').read_text(encoding='utf-8'))

    def test_legal_documents_precede_terms_agreement_and_submit(self):
        doc = self.pages['download.html']
        checkbox, = doc.all('input')
        self.assertEqual(checkbox.get('type'), 'checkbox')
        self.assertIn('required', checkbox)
        self.assertNotIn('checked', checkbox)
        self.assertNotIn('name', checkbox)
        self.assertEqual(checkbox.get('id'), 'accept-beta-terms')
        submit = next(i for i, (tag, a) in enumerate(doc.tags) if tag == 'form' and a.get('id') == 'beta-download-form')
        for reference in ('beta-terms.html', 'privacy.html', 'privacy.html#kvkk'):
            self.assertTrue(any(a.get('href') == reference for _, a in doc.tags[:submit]))
        for name in LEGAL:
            self.assertTrue(any(a.get('lang') == 'tr' and tag == 'section' for tag, a in self.pages[name].tags))
            self.assertIn('Draft for review', (ROOT / name).read_text(encoding='utf-8'))

    def test_responsive_and_theme_rules(self):
        css = ''.join((ROOT / 'assets/site.css').read_text(encoding='utf-8').split())
        for token in ('@media(max-width:720px)', 'prefers-color-scheme:dark', 'focus-visible', 'prefers-reduced-motion', 'overflow:auto'):
            self.assertIn(token, css)

    def test_development_scope_disclosure(self):
        self.assertIn('0.9.0 is in development', (ROOT / 'index.html').read_text(encoding='utf-8'))
        self.assertIn('explicit original retention', (ROOT / 'features.html').read_text(encoding='utf-8'))
        self.assertIn('Outstanding release gates', (ROOT / 'changelog.html').read_text(encoding='utf-8'))
        self.assertIn('explicit original-retention approval', (ROOT / 'docs.html').read_text(encoding='utf-8'))


if __name__ == '__main__':
    result = unittest.TextTestRunner(verbosity=2).run(unittest.defaultTestLoader.loadTestsFromTestCase(WebsiteTests))
    emit_unittest(result)
    raise SystemExit(0 if result.wasSuccessful() else 1)
