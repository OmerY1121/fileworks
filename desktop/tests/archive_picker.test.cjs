"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const desktop = path.join(__dirname, "..");

const source = fs.readFileSync(
    path.join(desktop, "ui/archive_forms.js"),
    "utf8"
);

class MockElement {
    constructor(tag) {
        this.tagName = tag;
        this.children = [];
        this.textContent = "";
        this.value = "";
        this.disabled = false;
        this.focused = false;
        this.isConnected = true;
        this.listeners = new Map();
    }

    append(...children) {
        this.children.push(...children);
    }

    addEventListener(name, callback) {
        this.listeners.set(name, callback);
    }

    setAttribute(name, value) {
        this[name] = value;
    }

    focus() {
        this.focused = true;
    }

    async click() {
        if (!this.disabled) {
            await this.listeners.get("click")?.();
        }
    }
}

function setup(dialog) {
    const context = vm.createContext({
        document: {
            createElement: tag => new MockElement(tag)
        },

        FileonautArchiveStudio: {
            registerPanel() {}
        },

        __TAURI__: { dialog }
    });

    vm.runInContext(source, context);

    return context.FileonautArchiveForms;
}

function find(node, predicate) {
    if (predicate(node)) return node;

    for (const child of node.children) {
        const result = find(child, predicate);

        if (result) return result;
    }

    return null;
}

function findButton(root, title) {
    return find(root, node => {
        return node.tagName === "button"
            && node.textContent === title;
    });
}

test("supports single file selection", async () => {
    const ui = setup({
        open: async options => {
            assert.equal(options.multiple, false);
            assert.equal(options.directory, false);

            return "C:\\Files\\backup.zip";
        }
    });

    const field = ui.pathField("Archive", {
        picker: "open"
    });

    await findButton(field.row, "Browse").click();

    assert.equal(
        field.input.value,
        "C:\\Files\\backup.zip"
    );
});

test("supports multiple files and folder selection", async () => {
    const ui = setup({
        open: async options => {
            if (options.directory) {
                return "C:\\Documents";
            }

            assert.equal(options.multiple, true);

            return [
                "C:\\Files\\a.txt",
                "C:\\Files\\b.txt"
            ];
        }
    });

    const field = ui.pathField("Sources", {
        picker: "open",
        multiple: true
    });

    await findButton(field.row, "Add files").click();
    await findButton(field.row, "Add files").click();
    await findButton(field.row, "Add folder").click();

    assert.equal(
        field.input.value,
        [
            "C:\\Files\\a.txt",
            "C:\\Files\\b.txt",
            "C:\\Documents"
        ].join("\n")
    );
});

test("supports native save destination selection", async () => {
    const ui = setup({
        save: async () => "D:\\Backups\\archive.zip"
    });

    const field = ui.pathField("Destination", {
        picker: "save"
    });

    await findButton(field.row, "Browse").click();

    assert.equal(
        field.input.value,
        "D:\\Backups\\archive.zip"
    );
});

test("preserves input when native dialog is cancelled", async () => {
    const ui = setup({
        open: async () => null
    });

    const field = ui.pathField("Archive", {
        picker: "open"
    });

    field.input.value = "original.zip";

    await findButton(field.row, "Browse").click();

    assert.equal(field.input.value, "original.zip");
});

test("selects extraction parent without creating a destination", async () => {
    const ui = setup({
        open: async options => {
            assert.equal(options.directory, true);
            assert.equal(options.multiple, false);

            return "D:\\Backups";
        }
    });

    const field = ui.pathField("Destination", {
        picker: "destination"
    });

    await findButton(
        field.row,
        "Choose parent folder"
    ).click();

    assert.equal(field.input.value, "D:\\Backups\\");
    assert.equal(field.input.focused, true);
});

test("preserves manual path entry when native dialogs are unavailable", () => {
    const ui = setup(undefined);

    const field = ui.pathField("Archive", {
        picker: "open"
    });

    field.input.value = "manual.zip";

    assert.equal(field.input.value, "manual.zip");
    assert.equal(findButton(field.row, "Browse").disabled, true);
});

test("ignores a picker result after the user changes the path", async () => {
    let finish;
    const ui = setup({ open: () => new Promise(resolve => { finish = resolve; }) });
    const field = ui.pathField("Archive", { picker: "open" });
    const selection = findButton(field.row, "Browse").click();
    field.input.value = "manual.zip";
    finish("picked.zip");
    await selection;
    assert.equal(field.input.value, "manual.zip");
});

test("reports picker errors and restores button availability", async () => {
    const ui = setup({
        open: async () => {
            throw new Error("Dialog access denied");
        }
    });

    const field = ui.pathField("Archive", {
        picker: "open"
    });

    const button = findButton(field.row, "Browse");

    await button.click();

    assert.equal(button.disabled, false);

    assert.ok(find(field.row, node => {
        return node.textContent === "Dialog access denied";
    }));
});

test("limits native dialog permissions to open and save", () => {
    const capability = JSON.parse(
        fs.readFileSync(
            path.join(
                desktop,
                "src-tauri/capabilities/archive-dialog.json"
            ),
            "utf8"
        )
    );

    assert.equal(capability.identifier, "archive-dialog");

    assert.deepEqual(capability.permissions, [
        "dialog:allow-open",
        "dialog:allow-save"
    ]);

    assert.equal(capability.windows.length, 1);
    assert.ok(!capability.windows.includes("*"));

    assert.equal(capability.remote, undefined);
});
