"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const ui = path.join(__dirname, "../ui");
const read = file => fs.readFileSync(path.join(ui, file), "utf8");
const context = {};
vm.runInNewContext(read("tr.js"), context);
const tr = context.fileonautTurkish;

test("Turkish messages preserve every interpolation slot and cover literal keys", () => {
    for (const [key, value] of Object.entries(tr)) {
        assert.ok(value.trim(), key);
        assert.equal(value.split("{}").length, key.split("{}").length, key);
    }
    for (const file of fs.readdirSync(ui).filter(name => name.endsWith(".js"))) {
        for (const match of read(file).matchAll(/fwText\(("(?:[^"\\]|\\.)*")\s*[,)]/g)) {
            const key = JSON.parse(match[1]);
            assert.ok(Object.hasOwn(tr,key), file + " " + key);
        }
    }
});

test("both Windows setup languages are selectable and Explorer verbs use the selected language", () => {
    const nsis = JSON.parse(read("../src-tauri/tauri.windows.conf.json")).bundle.windows.nsis;
    assert.deepEqual(nsis.languages, ["English","Turkish"]);
    assert.equal(nsis.displayLanguageSelector,true);
    const hooks = read("../src-tauri/" + nsis.installerHooks);
    assert.match(hooks,/LANG_TURKISH/);
    assert.match(hooks,/LANG_ENGLISH/);
    assert.equal(hooks.match(/\$\(FileonautReview\)/g).length,2);
});
