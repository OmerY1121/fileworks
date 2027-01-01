"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const {test} = require("node:test");
const {readIcons} = require("../gui-tests/application-icons.cjs");

test("Windows app, installer, uninstaller and window icons use one multi-size logo", () => {
    const tauri = path.resolve(__dirname, "../src-tauri");
    const config = require("../src-tauri/tauri.windows.conf.json").bundle;
    const nsis = config.windows.nsis;
    assert.equal(nsis.installerIcon, "icons/icon.ico");
    assert.equal(nsis.uninstallerIcon, nsis.installerIcon);
    assert.ok(config.icon.includes(nsis.installerIcon));
    const images = readIcons();
    for (const size of [32, 128, 256]) {
        const icon = "icons/" + size + "x" + size + ".png";
        assert.ok(config.icon.includes(icon));
        assert.deepEqual(fs.readFileSync(path.join(tauri, icon)), images.get(size));
    }
    assert.deepEqual(fs.readFileSync(path.join(tauri, "icons/icon.png")), images.get(256));
    assert.deepEqual(fs.readFileSync(path.join(tauri, "../ui/fileonaut-mark.png")), images.get(128));
});

test("Fileonaut shows the new name and keeps the 0.10.4 installation identity", () => {
    const tauri = path.resolve(__dirname, "../src-tauri");
    const app = require("../src-tauri/tauri.conf.json");
    assert.equal(app.productName, "Fileonaut");
    assert.equal(app.app.windows[0].title, app.productName);
    assert.equal(app.identifier, "com.fileworks.desktop");
    const html = fs.readFileSync(path.join(tauri, "../ui/index.html"), "utf8");
    assert.ok(html.includes("<title>Fileonaut</title>"));
    assert.ok(html.includes("<strong>Fileonaut</strong>"));
    const {template, installerHooks} = require("../src-tauri/tauri.windows.conf.json").bundle.windows.nsis;
    const installer = fs.readFileSync(path.join(tauri, template), "utf8");
    const hooks = fs.readFileSync(path.join(tauri, installerHooks), "utf8");
    assert.ok(installer.includes('!define UNINSTKEY "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\FileWorks"'));
    assert.ok(installer.includes('!define MANUPRODUCTKEY "${MANUKEY}\\FileWorks"'));
    for (const folder of ["$DESKTOP", "$SMPROGRAMS"]) {
        assert.ok(installer.includes('!insertmacro MigrateFileWorksShortcut "' + folder + '"'));
    }
    assert.ok(hooks.includes('!insertmacro IsShortcutTarget "${folder}\\FileWorks.lnk" "$INSTDIR\\fileworks-desktop.exe"'));
});
