"use strict";

// Run only on a fresh GitHub-hosted Windows VM. Never touch an existing installation.
const assert = require("node:assert/strict");
const { spawn, spawnSync } = require("node:child_process");
const { createHash, randomUUID } = require("node:crypto");
const fs = require("node:fs");
const path = require("node:path");
const { setTimeout: delay } = require("node:timers/promises");
const { chromium } = require("@playwright/test");

assert.equal(process.platform, "win32");
assert.equal(process.env.RUNNER_ENVIRONMENT, "github-hosted");
assert.equal(process.env.GITHUB_ACTIONS, "true");
const tmp = fs.mkdtempSync(path.join(process.env.RUNNER_TEMP, "FileWorks-"));
const dist = path.resolve(__dirname, "../../dist");
const version = fs.readFileSync(path.resolve(__dirname, "../../VERSION"), "utf8").trim();
const signed = process.argv.includes("--signed");
const setup = signed ? path.resolve(__dirname, "../../candidate/FileWorks-setup.exe")
    : path.join(dist, "FileWorks_" + version + "_x64-setup.exe");
const previous = path.join(tmp, "previous.exe");
const installed = path.join(process.env.LOCALAPPDATA, "FileWorks");
const app = path.join(installed, "fileworks-desktop.exe");
const uninstall = path.join(installed, "uninstall.exe");
const digest = file => createHash("sha256").update(fs.readFileSync(file)).digest("hex");
const verbs = [
    ["Directory", "FileWorksDelivery", "--delivery"],
    ["*", "FileWorkszip", "--zip"],
    ["SystemFileAssociations\\.zip", "FileWorksextract", "--extract"]
];

function checkExplorer(present) {
    for (const [type, verb, option] of verbs) {
        const key = ["HKCU", "Software", "Classes", type, "shell", verb, "command"].join("\\");
        const result = spawnSync("reg.exe", ["query", key, "/ve"], { encoding: "utf8" });
        assert.equal(result.status, present ? 0 : 1, verb);
        if (present) assert.ok(result.stdout.toLowerCase().includes(
            ('"' + app + '" ' + option + ' "%1"').toLowerCase()), verb);
    }
}

function install(file) {
    const result = spawnSync(file, ["/S"], { timeout: 100000 });
    assert.equal(result.status, 0, String(result.error || file));
    assert.ok(fs.existsSync(app), "Expected current-user executable");
    assert.ok(fs.existsSync(uninstall), "Missing uninstaller");
    checkExplorer(true);
    if (file !== setup) return;
    const original = signed
        ? path.resolve(__dirname, "../src-tauri/target/x86_64-pc-windows-msvc/release/fileworks-desktop.exe")
        : path.join(dist, "fileworks-desktop.exe");
    // Only NSIS's first Tauri bundle marker differs from the standalone build.
    const expected = fs.readFileSync(original);
    const offset = expected.indexOf("__TAURI_BUNDLE_TYPE_VAR_UNK");
    if (offset !== -1) expected.write("__TAURI_BUNDLE_TYPE_VAR_NSS", offset, "ascii");
    assert.equal(digest(app), createHash("sha256").update(expected).digest("hex"));
    if (signed) assert.equal(digest(app + ".fw.sig"), digest(original + ".fw.sig"));
}

async function remove() {
    assert.equal(spawnSync(uninstall, ["/S"], { timeout: 60000 }).status, 0);
    for (let i = 0; i < 80 && (fs.existsSync(app) || fs.existsSync(uninstall)); i++) await delay(250);
    assert.ok(!fs.existsSync(app) && !fs.existsSync(uninstall), "Uninstall incomplete");
    checkExplorer(false);
    console.log("Uninstall and Explorer cleanup passed");
}

async function launch(profile, expected, scenario, test) {
    // WebView2 can place its Chromium profile in a runtime-specific subdirectory.
    const listener = require("node:net").createServer();
    await new Promise((resolve, reject) => {
        listener.once("error", reject);
        listener.listen(0, "127.0.0.1", resolve);
    });
    const port = listener.address().port;
    await new Promise(resolve => listener.close(resolve));
    const endpoint = "http://127.0.0.1:" + port;
    console.log("Launching FileWorks " + expected);
    const child = spawn(app, [], { env: {
        ...process.env,
        WEBVIEW2_USER_DATA_FOLDER: profile,
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=" + port + " --remote-debugging-address=127.0.0.1"
    } });
    let browser;
    try {
        let ready = false;
        for (let i = 0; i < 60; i++) {
            assert.equal(child.exitCode, null, "FileWorks exited before starting WebView2");
            ready = await fetch(endpoint + "/json/version", { signal: AbortSignal.timeout(1000) })
                .then(r => r.ok).catch(() => false);
            if (ready) break;
            await delay(250);
        }
        if (!ready) {
            console.log("WebView2 automation unavailable. Testing the installed UI through Windows UI Automation.");
            const ui = spawnSync("powershell.exe", ["-NoProfile", "-File", path.join(__dirname, "windows-window.ps1"),
                String(child.pid), expected, expected === "0.10.4" ? "previous" : scenario],
                { stdio: "inherit", timeout: 90000 });
            assert.equal(ui.status, 0, "Windows UI Automation failed");
            return;
        }
        browser = await chromium.connectOverCDP(endpoint, { timeout: 20000 });
        let page;
        for (let i = 0; i < 100 && !page; i++) {
            page = browser.contexts().flatMap(c => c.pages()).find(p => /^https?:\/\/tauri\.localhost\//.test(p.url()));
            if (!page) await delay(200);
        }
        assert.ok(page, "No FileWorks window");
        page.setDefaultTimeout(15000);
        await page.waitForFunction(() => window.__TAURI__?.core?.invoke !== undefined);
        const invoke = (cmd, args = {}) => page.evaluate(([c, a]) => window.__TAURI__.core.invoke(c, a), [cmd, args]);
        assert.equal(await invoke("app_version"), expected);
        console.log("Native WebView2 and app_version passed for " + expected);
        await test(page, invoke);
    } finally {
        if (browser) await browser.close();
        if (child.exitCode === null) {
            spawnSync("pwsh.exe", ["-NoProfile", "-Command", "(Get-Process -Id " + child.pid + ").CloseMainWindow()"]);
            for (let i = 0; i < 40 && child.exitCode === null; i++) await delay(200);
            if (child.exitCode === null) child.kill();
        }
        await delay(1000);
    }
}

async function exercise(page, invoke) {
    await page.locator("#welcome-update-auto").waitFor({ state: "attached" });
    assert.equal(await invoke("signed_update_available"), true);
    assert.equal(await page.locator("#welcome-update-auto").isChecked(), true);
    await page.locator("#welcome-update-auto").uncheck();
    await page.locator("#terms-agreement").check();
    await page.locator("#privacy-read").check();
    await page.getByRole("button", { name: /Accept and continue|Kabul et ve devam et/ }).click();
    await page.locator("#terms").waitFor({ state: "hidden" });
    assert.equal(await page.locator("#update-channel").inputValue(), "stable");
    assert.equal(await page.locator("#update-auto").isChecked(), false);
    await page.context().setOffline(true);
    const root = fs.mkdtempSync(path.join(tmp, "Örnek-"));
    const source = path.join(root, "çalışma.txt");
    const destination = path.join(root, "copy.txt");
    const target = path.join(root, "recovered.txt");
    fs.writeFileSync(source, "FileWorks test\n", { flag: "wx" });
    const hash = digest(source);
    console.log("Startup preferences and local terms passed");
    const listing = await invoke("list_directory", { path: root });
    assert.equal(listing.entries[0].name, path.basename(source));
    const jobId = randomUUID();
    const scan = await invoke("storage_scan_directory", { jobId, root });
    assert.equal(scan.complete, true);
    await invoke("storage_clear_scan", { jobId });
    console.log("Unicode listing and disk scan passed");
    const expectedIdentity = await invoke("capture_source_identity", { source });
    const copy = await invoke("execute_file_operation", { request: {
        jobId: randomUUID(), action: "copy", source, expectedIdentity, destination, policy: "reject"
    } });
    assert.ok(copy.completed, copy.message);
    assert.equal(digest(destination), hash);
    const journal = await invoke("list_operation_history");
    const row = journal.find(r => r.destination?.endsWith(destination) && r.actions.includes("undo-copy"));
    assert.ok(row, "Copy missing from history");
    const undo = await invoke("run_history_action", { id: row.id, action: "undo-copy", target });
    assert.ok(undo.completed, undo.message);
    assert.ok(!fs.existsSync(destination));
    assert.equal(digest(target), hash);
    assert.equal(digest(source), hash);
    console.log("WebView2 offline, Unicode listing, disk scan, native copy and undo passed");
}

async function main() {
    assert.ok(!fs.existsSync(installed));
    assert.ok(!fs.existsSync(path.join(process.env.LOCALAPPDATA, "com.fileworks.desktop")));
    checkExplorer(false);
    const url = "https://github.com/OmerY1121/fileworks-releases/releases/download/v0.10.4/FileWorks-setup.exe";
    const download = spawnSync("curl.exe", ["-q", "-fsSL", "--proto", "=https", "--retry", "2",
        "--max-time", "60", "--output", previous, url]);
    assert.equal(download.status, 0, "Cannot download 0.10.4");
    assert.equal(digest(previous), "096cca3fe51dd99f9b975ff74a0c327b2ef601643aca3c89ddeac7bdbce40607");
    const sharedProfile = path.join(tmp, "profile");
    install(setup);
    console.log("Clean install and Explorer registration passed");
    await launch(sharedProfile, version, "clean", exercise);
    await remove();
    install(previous);
    const profile = sharedProfile;
    await launch(profile, "0.10.4", "previous", async page => {
        await page.evaluate(() => {
            localStorage.setItem("fileworks.update.auto", "false");
            localStorage.setItem("fileworks.update.channel", "beta");
        });
    });
    install(setup);
    await launch(profile, version, "upgrade", async (page, invoke) => {
        await page.waitForFunction(() => !document.querySelector("#signed-update-panel").hidden);
        assert.equal(await invoke("signed_update_available"), true);
        assert.equal(await page.locator("#update-auto").isChecked(), false);
        assert.equal(await page.locator("#update-channel").inputValue(), "beta");
        assert.ok((await invoke("list_operation_history")).some(r => r.actions && r.destination?.endsWith("copy.txt")));
    });
    console.log("Upgrade from 0.10.4 and update preference passed");
    await remove();
}

main().catch(error => { console.error(error); process.exitCode = 1; });
