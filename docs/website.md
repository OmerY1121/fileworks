# Official website (development)

The static English-language website is in `website/`. It uses the existing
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

Do not expose downloads until the exact release commit has passed the release
checklist, including Windows runtime and recovery safety checks. Update the
Download page with the actual verified release version, asset and checksum URLs,
requirements and signing status; update feature limitations and changelog from
confirmed results. Review the website tests to replace the pre-publication gate
assertions when intentionally publishing. Never publish internal CI artifacts or
invent a release URL. Remove the crawler restriction only on approved publication.
