# Official website (development)

The static English-language website and bilingual legal pages are in `website/`. They use the existing
FileWorks icon, system fonts, local CSS and no JavaScript or third-party assets.
No package installation or build step is required.

## Preview

From the repository root, run `python3 -m http.server 8766 --bind 127.0.0.1 --directory website`.
In Codespaces, keep the forwarded port private. Open port 8766 in a browser.
Stop the server with Ctrl+C. Only the website directory is served.

## Validation and deployment

Run `python3 scripts/test_python.py website`. The checks also run in the
existing Python validation step. Inspect the pages at mobile and desktop sizes
and in light/dark mode before deployment.

A static host can publish the contents of `website/` (for example, Cloudflare
Pages using `website` as output directory, no build command). `_headers`
contains security headers for compatible hosting; configure equivalent response
headers on other hosts. Verify actual response headers after deployment.
No hosting account, domain, public deployment or analytics is configured here.
`robots.txt` asks crawlers not to index this development site; it is not access
control. Keep previews private until publication is approved.

## Publication gate

The download page shows English and Turkish terms of use and privacy drafts before
a disabled installer form. Review the legal notices before enabling downloads.
The required checkbox is for the terms of use. Since it has no form field name, the
form sends no checkbox value. Keep privacy information and any optional consent
separate from acceptance of the terms.

After the exact release commit passes the release checklist and the legal texts
are approved, update the site with the verified release version, requirements,
checksum and signing status. Publish the approved legal texts, then point the
download form's action to the approved same-origin installer path and enable its
submit button. Update feature limitations, changelog and website tests from
confirmed results. Keep internal CI artifacts private and remove the crawler
restriction on approved publication.
