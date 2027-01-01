"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const root = path.join(__dirname, "../ui");

function setup(invoke, includeAdvanced = false) {
    const panels = new Map();

    const context = vm.createContext({
        FileonautArchiveStudio: {
            registerPanel: (id, renderer) => {
                panels.set(id, renderer);
            }
        },

        crypto: {
            randomUUID: () => "archive-test-job"
        },

        __TAURI__: {
            core: { invoke }
        }
    });

    for (const file of [
        "archive_forms.js",
        "archive_basic.js",
        ...(includeAdvanced ? ["archive_advanced.js"] : [])
    ]) {
        vm.runInContext(
            fs.readFileSync(path.join(root, file), "utf8"),
            context
        );
    }

    return {
        panels,
        context,
        ui: context.FileonautArchiveForms
    };
}

function normalize(value) {
    return JSON.parse(JSON.stringify(value));
}

test("registers four basic archive panels", () => {
    const { panels } = setup();

    assert.deepEqual(
        [...panels.keys()],
        ["create", "extract", "inspect", "xray"]
    );

    for (const renderer of panels.values()) {
        assert.equal(typeof renderer, "function");
    }
});

test("preserves and deduplicates source paths", () => {
    const { ui } = setup();

    assert.deepEqual(
        Array.from(ui.sourcePaths("a.txt\r\nb.txt\n\n a.txt")),
        ["a.txt", "b.txt", " a.txt"]
    );

    assert.throws(() => ui.sourcePaths(""));
    assert.throws(() => ui.sourcePaths("a\0.txt"));
});

test("builds create requests with supported compression settings", () => {
    const { ui } = setup();

    const values = {
        sources: "a.txt\nb.txt",
        destination: "archive.zip",
        format: "zip",
        compression: "balanced"
    };

    assert.deepEqual(
        normalize(ui.buildRequest("create", values)),
        {
            operation: "create",
            sources: ["a.txt", "b.txt"],
            destination: "archive.zip",
            format: "zip",
            compression: "balanced"
        }
    );

    const tar = ui.buildRequest("create", {
        ...values,
        format: "tar"
    });

    assert.equal(tar.compression, "store");
});

test("rejects invalid archive creation requests", () => {
    const { ui } = setup();

    const values = {
        sources: "a.txt\nb.txt",
        destination: "archive.zip",
        format: "zip",
        compression: "balanced"
    };

    for (const override of [
        { sources: "" },
        { destination: "" },
        { format: "unknown" },
        { compression: "unknown" },
        { format: "gzip" }
    ]) {
        assert.throws(() => {
            ui.buildRequest("create", {
                ...values,
                ...override
            });
        });
    }
});

test("builds extraction requests", () => {
    const { ui } = setup();

    assert.deepEqual(
        normalize(ui.buildRequest("extract", {
            source: "archive.zip",
            destination: "output"
        })),
        {
            operation: "extract",
            source: "archive.zip",
            destination: "output"
        }
    );

    assert.throws(() => ui.buildRequest("extract", {
        source: "",
        destination: "output"
    }));
});

test("supports all inspection modes", () => {
    const { ui } = setup();

    for (const mode of ["inspect", "verify", "hash"]) {
        const request = ui.buildRequest("inspect", {
            source: "archive.zip",
            mode
        });

        assert.equal(request.operation, mode);
        assert.equal(request.source, "archive.zip");
    }

    assert.throws(() => ui.buildRequest("inspect", {
        source: "archive.zip",
        mode: "unknown"
    }));
});

test("builds X-Ray verification requests", () => {
    const { ui } = setup();

    for (const verify of [true, false]) {
        assert.deepEqual(
            normalize(ui.buildRequest("xray", {
                source: "archive.zip",
                verify
            })),
            {
                operation: "xray",
                source: "archive.zip",
                verify
            }
        );
    }
});

test("formats binary storage units correctly", () => {
    const { ui } = setup();

    assert.equal(ui.bytes(0), "0 B");
    assert.equal(ui.bytes(1024), "1.00 KiB");
    assert.equal(ui.bytes(1048576), "1.00 MiB");
    assert.equal(ui.bytes(null), "—");
    assert.equal(ui.bytes(-1), "—");
});

test("sends archive requests to the backend", async () => {
    const { ui } = setup(async (command, args) => {
        assert.equal(command, "archive_studio_run");
        assert.equal(args.jobId, "archive-test-job");
        assert.equal(args.request.operation, "inspect");

        return {
            job_id: args.jobId,
            ok: true,
            data: { files: 1 }
        };
    });

    const result = await ui.execute({
        operation: "inspect",
        source: "archive.zip"
    });

    assert.equal(result.files, 1);
    assert.equal(ui.activeJob(), null);
});

test("prevents concurrent submissions and releases failed jobs", async () => {
    let finish;

    const { ui } = setup(() => {
        return new Promise(resolve => {
            finish = resolve;
        });
    });

    const request = {
        operation: "inspect",
        source: "archive.zip"
    };

    const first = ui.execute(request);

    assert.equal(ui.activeJob(), "archive-test-job");

    await assert.rejects(ui.execute(request), /running/);

    finish({
        job_id: "archive-test-job",
        ok: false,
        error: "Invalid archive"
    });

    await assert.rejects(first, /Invalid archive/);

    assert.equal(ui.activeJob(), null);
});

test("registers all eight Archive Studio panels", () => {
    const { panels } = setup(undefined, true);

    assert.deepEqual(
        [...panels.keys()],
        [
            "create",
            "extract",
            "inspect",
            "xray",
            "diff",
            "verified",
            "simulate",
            "advise"
        ]
    );
});

test("builds quick and deep archive comparison requests", () => {
    const { ui } = setup(undefined, true);

    for (const deep of [true, false]) {
        assert.deepEqual(
            normalize(ui.buildRequest("diff", {
                left: "left.zip",
                right: "right.tar",
                deep
            })),
            {
                operation: "diff",
                left: "left.zip",
                right: "right.tar",
                deep
            }
        );
    }
});

test("rejects incomplete comparison requests", () => {
    const { ui } = setup(undefined, true);

    for (const values of [
        { left: "", right: "right.zip" },
        { left: "left.zip", right: "" },
        { left: "left\0.zip", right: "right.zip" }
    ]) {
        assert.throws(() => ui.buildRequest("diff", values));
    }
});

test("supports automatic and custom manifest destinations", () => {
    const { ui } = setup(undefined, true);

    for (const destination of [undefined, "", "   "]) {
        assert.deepEqual(
            normalize(ui.buildRequest("manifest_create", {
                source: "backup.zip",
                destination
            })),
            {
                operation: "manifest_create",
                source: "backup.zip",
                destination: null
            }
        );
    }

    const request = ui.buildRequest("manifest_create", {
        source: "backup.zip",
        destination: "backup.json"
    });

    assert.equal(request.destination, "backup.json");

    assert.throws(() => ui.buildRequest("manifest_create", {
        source: ""
    }));
});

test("builds manifest verification requests", () => {
    const { ui } = setup(undefined, true);

    assert.deepEqual(
        normalize(ui.buildRequest("manifest_verify", {
            source: "backup.zip",
            manifest: "backup.zip.fwmanifest.json"
        })),
        {
            operation: "manifest_verify",
            source: "backup.zip",
            manifest: "backup.zip.fwmanifest.json"
        }
    );

    assert.throws(() => ui.buildRequest("manifest_verify", {
        source: "backup.zip",
        manifest: ""
    }));
});

test("builds extraction simulation requests", () => {
    const { ui } = setup(undefined, true);

    assert.deepEqual(
        normalize(ui.buildRequest("simulate", {
            source: "backup.zip",
            destination: "output"
        })),
        {
            operation: "simulate",
            source: "backup.zip",
            destination: "output"
        }
    );

    assert.throws(() => ui.buildRequest("simulate", {
        source: "backup.zip",
        destination: ""
    }));
});

test("supports all compression advisor goals", () => {
    const { ui } = setup(undefined, true);

    for (const goal of [
        "compatibility",
        "speed",
        "smallest_size",
        "unix_compatibility"
    ]) {
        assert.deepEqual(
            normalize(ui.buildRequest("advise", {
                sources: "a.txt\nb.txt\na.txt",
                goal
            })),
            {
                operation: "advise",
                sources: ["a.txt", "b.txt"],
                goal
            }
        );
    }
});

test("rejects invalid compression advisor requests", () => {
    const { ui } = setup(undefined, true);

    assert.throws(() => ui.buildRequest("advise", {
        sources: "data.txt",
        goal: "unknown"
    }));

    assert.throws(() => ui.buildRequest("advise", {
        sources: "",
        goal: "compatibility"
    }));
});

test("preserves unsuccessful integrity verification results", async () => {
    const { ui } = setup(async (command, args) => {
        assert.equal(command, "archive_studio_run");

        return {
            job_id: args.jobId,
            ok: true,
            data: {
                operation: "manifest_verify",
                verified: false,
                counts: { modified: 1 }
            }
        };
    }, true);

    const result = await ui.execute(
        ui.buildRequest("manifest_verify", {
            source: "archive.zip",
            manifest: "manifest.json"
        })
    );

    assert.equal(result.verified, false);
    assert.equal(result.counts.modified, 1);
    assert.equal(ui.activeJob(), null);
});

test("loads advanced panels after shared form helpers", () => {
    const html = fs.readFileSync(
        path.join(root, "index.html"),
        "utf8"
    );

    const forms = html.indexOf('src="archive_forms.js"');
    const basic = html.indexOf('src="archive_basic.js"');
    const advanced = html.indexOf('src="archive_advanced.js"');

    assert.ok(forms >= 0);
    assert.ok(basic > forms);
    assert.ok(advanced > basic);
});

test("filters archive differences without showing matching entries", async () => {
    class Element {
        constructor(tag) {
            this.tagName = tag;
            this.children = [];
            this.listeners = new Map();
            this.dataset = {};
            this.value = "";
            this.textContent = "";
            this.disabled = false;
        }

        append(...children) {
            this.children.push(...children);
        }

        replaceChildren(...children) {
            this.children = children;
        }

        setAttribute() {}

        addEventListener(name, callback) {
            this.listeners.set(name, callback);
        }
    }

    function all(node, predicate) {
        return [
            ...(predicate(node) ? [node] : []),
            ...node.children.flatMap(child => all(child, predicate))
        ];
    }

    const { panels, context } = setup(async (_, args) => ({
        job_id: args.jobId,
        ok: true,
        data: {
            deep: true,
            has_differences: true,
            added: 1,
            removed: 0,
            changed: 0,
            metadata_matches: 0,
            content_matches: 1,
            unverified: 0,
            entries: [
                {
                    name: "same.txt",
                    kind: "ContentMatch",
                    left: { bytes: 3 },
                    right: { bytes: 3 }
                },
                {
                    name: "new.txt",
                    kind: "Added",
                    left: null,
                    right: { bytes: 4 }
                }
            ]
        }
    }), true);

    context.document = {
        createElement: tag => new Element(tag)
    };

    const panel = new Element("section");

    panels.get("diff")(panel);

    const inputs = all(panel, node => node.tagName === "input");

    inputs[0].value = "left.zip";
    inputs[1].value = "right.zip";

    const mode = all(panel, node => node.tagName === "select")[0];

    mode.value = "deep";

    const form = all(panel, node => node.tagName === "form")[0];

    await form.listeners.get("submit")({
        preventDefault() {}
    });

    assert.equal(
        all(panel, node => node.textContent === "new.txt").length,
        1
    );

    assert.equal(
        all(panel, node => node.textContent === "same.txt").length,
        0
    );

    const selects = all(panel, node => node.tagName === "select");

    const filter = selects[1];

    filter.value = "all";
    filter.listeners.get("change")();

    assert.equal(
        all(panel, node => node.textContent === "same.txt").length,
        1
    );
});

test("preserves leading and trailing spaces in paths", () => {
    const { ui } = setup();

    const source = "/tmp/ report.txt ";
    const destination = "/tmp/ archive.zip ";

    const request = ui.buildRequest("create", {
        sources: source,
        destination,
        format: "zip",
        compression: "balanced"
    });

    assert.equal(request.sources[0], source);
    assert.equal(request.destination, destination);
});

test("deduplicates only identical source paths", () => {
    const { ui } = setup();

    const result = ui.sourcePaths(
        "file.txt\nfile.txt \n file.txt\nfile.txt\n   "
    );

    assert.deepEqual(
        Array.from(result),
        ["file.txt", "file.txt ", " file.txt"]
    );
});
