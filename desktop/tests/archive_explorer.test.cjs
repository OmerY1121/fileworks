"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const root = path.join(__dirname, "../ui");

const context = vm.createContext({});

vm.runInContext(
    fs.readFileSync(
        path.join(root, "archive_explorer.js"),
        "utf8"
    ),
    context
);

const api = context.FileonautArchiveExplorer;

function file(path) {
    return { path, kind: "file" };
}

function directory(path) {
    return { path, kind: "directory" };
}

function panels(entry, other) {
    return Array.from(
        api.actionsFor(entry, other),
        action => action.panel
    );
}

function normalize(value) {
    return JSON.parse(JSON.stringify(value));
}

test("supports archive actions for normal files", () => {
    assert.deepEqual(
        panels(file("C:\\Files\\report.txt")),
        ["create", "advise"]
    );
});

test("supports archive actions for directories", () => {
    assert.deepEqual(
        panels(directory("C:\\Documents")),
        ["create", "advise"]
    );
});

test("recognizes supported archive extensions", () => {
    for (const extension of [
        "zip", "tar", "tar.gz", "tgz", "gz", "gzip", "ZIP"
    ]) {
        assert.equal(
            api.isArchive(file(`backup.${extension}`)),
            true
        );
    }

    assert.equal(
        api.isArchive(file("archive.zip.exe")),
        false
    );

    assert.equal(
        api.isArchive(directory("backup.zip")),
        false
    );
});

test("exposes all supported single-archive actions", () => {
    assert.deepEqual(
        panels(file("backup.zip")),
        [
            "create",
            "advise",
            "extract",
            "inspect",
            "xray",
            "verified",
            "simulate"
        ]
    );
});

test("rejects invalid selections and symbolic links", () => {
    for (const entry of [
        null,
        undefined,
        {},
        file(""),
        file(" "),
        file("a\0.zip"),
        { kind: "link", path: "backup.zip" },
        { kind: "other", path: "backup.zip" }
    ]) {
        assert.deepEqual(panels(entry), []);
    }
});

test("builds dual-pane comparison requests", () => {
    const actions = api.actionsFor(
        file("C:\\First\\backup.zip"),
        file("D:\\Second\\backup.tar.gz")
    );

    const diff = actions.find(action => action.panel === "diff");

    assert.ok(diff);

    assert.deepEqual(normalize(diff.values), {
        left: "C:\\First\\backup.zip",
        right: "D:\\Second\\backup.tar.gz"
    });
});

test("does not compare identical paths or unsupported files", () => {
    for (const other of [
        null,
        file("backup.zip"),
        file("report.txt"),
        directory("other.zip")
    ]) {
        assert.ok(
            !panels(file("backup.zip"), other).includes("diff")
        );
    }
});

test("preserves Windows paths and Unicode filenames", () => {
    const selected = file(
        "C:\\Dosyalar\\Çalışma sonuçları.zip"
    );

    const actions = api.actionsFor(selected);

    const create = actions.find(
        action => action.panel === "create"
    );

    const manifest = actions.find(
        action => action.panel === "verified"
    );

    assert.equal(
        create.values.sources,
        selected.path
    );

    assert.equal(
        manifest.values.manifestSource,
        selected.path
    );
});

function formFixture(initial = "", destination = "") {
    let cleared = false;

    const message = {
        textContent: "Previous operation completed."
    };

    const result = {
        classList: {
            contains: name => name === "fw-archive-result"
        },
        replaceChildren() {
            cleared = true;
        }
    };

    const form = {
        nextElementSibling: result,

        querySelector(selector) {
            if (selector.includes("destination")) return output;
            if (selector.includes("message")) return message;
            return null;
        }
    };

    function field(value) {
        return {
            value,
            closest: () => form,
            focus() {}
        };
    }

    const source = field(initial);
    const output = field(destination);

    const body = {
        querySelector(selector) {
            if (selector.includes('"source"')) return source;
            if (selector.includes('"destination"')) return output;
            return null;
        }
    };

    return {
        body,
        source,
        output,
        message,
        cleared: () => cleared
    };
}

test("transfers selected archive into an empty form", () => {
    const f = formFixture();

    assert.equal(
        api.applyFields(
            f.body,
            { source: "new.zip" },
            () => {
                throw new Error("Confirmation not expected");
            }
        ),
        true
    );

    assert.equal(f.source.value, "new.zip");
    assert.equal(f.cleared(), true);
    assert.equal(f.message.textContent, "");
});

test("clears stale destinations after confirmed replacement", () => {
    const f = formFixture("old.zip", "old-output");

    let confirmations = 0;

    assert.equal(
        api.applyFields(
            f.body,
            { source: "new.zip" },
            () => {
                confirmations++;
                return true;
            }
        ),
        true
    );

    assert.equal(confirmations, 1);
    assert.equal(f.source.value, "new.zip");
    assert.equal(f.output.value, "");
    assert.equal(f.cleared(), true);
});

test("preserves existing inputs if replacement is declined", () => {
    const f = formFixture("old.zip", "old-output");

    assert.equal(
        api.applyFields(
            f.body,
            { source: "new.zip" },
            () => false
        ),
        false
    );

    assert.equal(f.source.value, "old.zip");
    assert.equal(f.output.value, "old-output");
    assert.equal(f.cleared(), false);
});

test("rejects unavailable fields without modifying existing inputs", () => {
    const f = formFixture("old.zip", "old-output");

    assert.throws(() => api.applyFields(
        f.body,
        {
            source: "new.zip",
            missing: "missing.zip"
        },
        () => true
    ));

    assert.equal(f.source.value, "old.zip");
    assert.equal(f.output.value, "old-output");
    assert.equal(f.cleared(), false);
});

test("registers Explorer context-menu and keyboard integration", () => {
    const explorer = fs.readFileSync(
        path.join(root, "explorer.js"),
        "utf8"
    );

    const html = fs.readFileSync(
        path.join(root, "index.html"),
        "utf8"
    );

    assert.ok(explorer.includes('addEventListener("contextmenu"'));
    assert.ok(explorer.includes('event.key === "F10"'));
    assert.ok(explorer.includes('event.key === "ContextMenu"'));

    const explorerScript = html.indexOf('src="explorer.js"');
    const archiveScript = html.indexOf('src="archive_explorer.js"');

    assert.ok(explorerScript >= 0);
    assert.ok(archiveScript > explorerScript);
});

test("exposes all required archive handoff fields", () => {
    const basic = fs.readFileSync(
        path.join(root, "archive_basic.js"),
        "utf8"
    );

    const advanced = fs.readFileSync(
        path.join(root, "archive_advanced.js"),
        "utf8"
    );

    for (const key of ["source", "sources", "destination"]) {
        assert.ok(
            basic.includes(`dataset.archiveHandoff = "${key}"`)
        );
    }

    for (const key of [
        "left", "right", "manifestSource", "source", "sources"
    ]) {
        assert.ok(
            advanced.includes(`dataset.archiveHandoff = "${key}"`)
        );
    }
});

test("suggests sibling outputs without overwriting existing files", () => {
    assert.equal(api.propose(["C:\\A.jpg"], "create", ["C:\\a.zip"]), "C:\\A (2).zip");
    assert.equal(api.propose(["/x/a.tar.gz"], "extract"), "/x/a");
    assert.equal(api.propose(["/x/a.txt.gz"], "extract", ["/x/a.txt"]), "/x/a (2).txt");
    assert.equal(api.propose(["/x/a", "/x/b"], "create"), "/x/Archive.zip");
});
