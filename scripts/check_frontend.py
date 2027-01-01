import json
import re
import unittest
from test_reporting import emit_unittest
from collections import Counter
from html.parser import HTMLParser
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
UI = ROOT / "desktop/ui"

SCRIPT_ORDER = [
    "tr.js",
    "i18n.js",
    "icons.js",
    "fileflow.js",
    "delivery_guard.js",
    "compare_studio.js",
    "archive_studio.js",
    "archive_progress.js",
    "archive_forms.js",
    "archive_basic.js",
    "archive_advanced.js",
    "app.js",
    "legal.js",
    "help.js",
    "storage_studio.js",
    "workspace_settings.js",
    "storage_disk.js",
    "storage_treemap.js",
    "storage_duplicates.js",
    "storage_photos.js",
    "storage_passport.js",
    "storage_family.js",
    "storage_cleanup.js",
    "storage_recovery.js",
    "storage_health.js",
    "explorer.js",
    "archive_explorer.js",
    "file_ops.js",
    "archive_queue.js",
    "tools.js",
    "history.js",
    "recycle.js",
    "path_pickers.js",
    "workspace_tools.js",
    "transfers.js",
    "workspace_actions.js",
]


class Document(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids = Counter()
        self.tags = Counter()
        self.closed = Counter()
        self.scripts = []
        self.references = []
        self.doctypes = 0

    def handle_decl(self, decl):
        if decl.lower() == "doctype html":
            self.doctypes += 1

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        self.tags[tag] += 1

        if "id" in attrs:
            self.ids[attrs["id"]] += 1

        if tag == "script" and "src" in attrs:
            self.scripts.append(attrs["src"])

        for attribute in ("for", "data-use-selection"):
            if attribute in attrs:
                self.references.append(attrs[attribute])

    def handle_endtag(self, tag):
        self.closed[tag] += 1


def validate(html, scripts):
    doc = Document()
    doc.feed(html)
    doc.close()

    errors = []

    if doc.doctypes != 1:
        errors.append("Invalid HTML document count")

    for tag in ("html", "head", "body"):
        if doc.tags[tag] != 1 or doc.closed[tag] != 1:
            errors.append(f"Invalid document element: {tag}")

    if not html.rstrip().lower().endswith("</html>"):
        errors.append("Unexpected content after HTML document")

    if re.search(r"EOFcat|<<['\"]?EOF", html):
        errors.append("Unexpected terminal command in HTML")

    for name, count in doc.ids.items():
        if count != 1:
            errors.append(f"Duplicate ID: {name}")

    if doc.scripts != SCRIPT_ORDER:
        errors.append("Invalid script loading order")

    if set(scripts) != set(doc.scripts):
        errors.append("Missing or unlinked script")

    for name in doc.references:
        if name not in doc.ids:
            errors.append(f"Missing HTML reference: {name}")

    for filename, text in scripts.items():
        required = set(re.findall(
            r'byId\(\s*["\']([^"\']+)["\']\s*\)',
            text
        ))

        required.update(re.findall(
            r'getElementById\(\s*["\']([^"\']+)["\']\s*\)',
            text
        ))

        for name in sorted(required):
            if name not in doc.ids:
                errors.append(
                    f"{filename}: Missing ID {name}"
                )

    app = scripts.get("app.js", "")

    pages = re.search(
        r'const toolPages\s*=\s*\[([^\]]*)\]',
        app
    )

    if not pages:
        errors.append("Missing tool navigation")
    else:
        names = re.findall(
            r'["\']([^"\']+)["\']',
            pages.group(1)
        )

        expected = {
            "hash", "compare", "compare-studio", "duplicates", "archive-studio",
            "storage-studio", "fileflow", "delivery-guard",
            "queue", "history", "recovery"
        }

        if set(names) != expected:
            errors.append("Incomplete tool navigation")

        for name in names:
            if f"{name}-view" not in doc.ids:
                errors.append(f"Missing view: {name}")

    tools = scripts.get("tools.js", "")

    for form, result in re.findall(
        r'bindTool\(\s*"([^"]+)",\s*"([^"]+)"',
        tools
    ):
        for name in (form, result):
            if name not in doc.ids:
                errors.append(f"Missing tool element: {name}")

    return errors


class FrontendTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.html = (UI / "index.html").read_text(
            encoding="utf-8"
        )

        cls.scripts = {
            path.name: path.read_text(encoding="utf-8")
            for path in UI.glob("*.js")
        }

    def test_offline_access_and_tool_labels(self):
        ui = UI
        old_labels = r"\b(?:FileFlow|Delivery ?Guard|Recovery Vault|Last Copy Guardian|File Passport|(?:Compare|Archive|Storage) Studio)\b|Kurtarma Kasası"
        for page in [ui / "index.html", *ui.glob("*.js")]:
            source = page.read_text(encoding="utf-8")
            self.assertNotRegex(source, r"license_portal|license_status|plan-link|beta-notice|beta-countdown|requires? Pro")
            self.assertNotRegex(source, old_labels)
        for name in ("app.js", "help.js", "legal.js", "index.html", "tr.js"):
            self.assertNotRegex((ui / name).read_text(encoding="utf-8"),
                                r"Compare plans|Paketleri karşılaştır|Activation code|Lisans kodu|Cloudflare")

    def test_current_frontend(self):
        errors = validate(self.html, self.scripts)
        self.assertEqual(errors, [], "\n".join(errors))

    def test_duplicate_document_is_rejected(self):
        errors = validate(
            self.html + self.html,
            self.scripts
        )
        self.assertIn("Invalid HTML document count", errors)

    def test_duplicate_id_is_rejected(self):
        html = self.html.replace(
            "</body>",
            '<div id="queue-list"></div></body>',
            1
        )

        self.assertIn(
            "Duplicate ID: queue-list",
            validate(html, self.scripts)
        )

    def test_missing_queue_element_is_rejected(self):
        html = self.html.replace(
            'id="queue-list"',
            'id="broken-queue"',
            1
        )

        self.assertIn(
            "file_ops.js: Missing ID queue-list",
            validate(html, self.scripts)
        )

    def test_missing_script_is_rejected(self):
        html = self.html.replace(
            '<script src="history.js" defer></script>',
            "",
            1
        )

        self.assertIn(
            "Missing or unlinked script",
            validate(html, self.scripts)
        )

    def test_terminal_content_is_rejected(self):
        html = self.html + "\nEOFcat > index.html"

        self.assertIn(
            "Unexpected terminal command in HTML",
            validate(html, self.scripts)
        )

    def test_missing_view_is_rejected(self):
        html = self.html.replace(
            'id="recovery-view"',
            'id="broken-recovery"',
            1
        )

        self.assertIn(
            "Missing view: recovery",
            validate(html, self.scripts)
        )

    def test_incomplete_navigation_is_rejected(self):
        scripts = dict(self.scripts)

        scripts["app.js"] = scripts["app.js"].replace(
            '"queue", "history", "recovery"];',
            '"queue", "history"];',
            1
        )

        self.assertIn(
            "Incomplete tool navigation",
            validate(self.html, scripts)
        )



    def test_native_dialog_permissions_are_minimal(self):
        capabilities = ROOT / "desktop/src-tauri/capabilities"

        dialogs = [
            json.loads(path.read_text(encoding="utf-8"))
            for path in sorted(capabilities.glob("*.json"))
        ]

        matches = [
            item for item in dialogs
            if item.get("identifier") == "archive-dialog"
        ]

        self.assertEqual(len(matches), 1)

        capability = matches[0]

        self.assertEqual(capability["windows"], ["main"])

        self.assertCountEqual(
            capability["permissions"],
            [
                "dialog:allow-open",
                "dialog:allow-save",
            ],
        )

        self.assertNotIn("remote", capability)

        for item in dialogs:
            if item.get("identifier") == "archive-dialog":
                continue

            permissions = item.get("permissions", [])

            self.assertFalse(
                any(
                    isinstance(permission, str)
                    and permission.startswith("dialog:")
                    for permission in permissions
                ),
                "Unexpected dialog permission in another capability",
            )

    def test_native_dialog_backend_is_registered(self):
        backend = (
            ROOT / "desktop/src-tauri/src/main.rs"
        ).read_text(encoding="utf-8")

        self.assertIn(
            ".plugin(tauri_plugin_dialog::init())",
            backend,
        )

        config = json.loads(
            (
                ROOT / "desktop/src-tauri/tauri.conf.json"
            ).read_text(encoding="utf-8")
        )

        self.assertTrue(config["app"]["withGlobalTauri"])

        self.assertTrue(
            any(
                window.get("label") == "main"
                for window in config["app"]["windows"]
            )
        )


if __name__ == "__main__":
    suite = unittest.defaultTestLoader.loadTestsFromTestCase(
        FrontendTests
    )

    result = unittest.TextTestRunner(
        verbosity=2
    ).run(suite)

    total = result.testsRun
    failed = len(result.failures) + len(result.errors)

    print("\n" + "=" * 45)
    print("       FRONTEND REGRESSION SUMMARY")
    print("=" * 45)
    print(f"Total tests : {total}")
    print(f"Passed      : {total - failed}")
    print(f"Failed      : {failed}")
    print("=" * 45)

    emit_unittest(result)
    raise SystemExit(0 if result.wasSuccessful() else 1)
