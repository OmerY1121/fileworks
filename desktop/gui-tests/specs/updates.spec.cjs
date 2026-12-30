"use strict";
const { test, expect } = require("../fixtures.cjs");
const { installWorkspaceMock } = require("../workspace-mock.cjs");

async function setup(page, failed = false) {
    await installWorkspaceMock(page, [], { updates: true });
    await page.addInitScript(failed => {
        const core = window.__TAURI__.core;
        core.Channel = class {};
        const manifest = channel => ({ version: "0.11.0", channel, bytes: 512, sha256: "test" });
        window.__fwWorkspaceMock.handlers = {
            signed_update_check: args => ({ manifest: manifest(args.channel), notes: "<b>Release notes</b>" }),
            signed_update_download: args => {
                args.progress.onmessage(512);
                if (failed) throw new Error("Invalid signature");
                return { id: 3, manifest: manifest(args.channel) };
            },
            signed_update_install: args => {
                window.installId = args.id;
                return { launched: true };
            }
        };
    }, failed);
    await page.goto("/");
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await expect(page.locator("#update-check")).toBeVisible();
}

test("review release notes, download and explicitly install", async ({ page }) => {
    await setup(page);
    await expect(page.locator("#update-auto")).toBeChecked();
    await page.locator("#update-channel").selectOption("beta");
    await page.locator("#update-check").click();
    await expect(page.locator("#update-notes")).toHaveText("<b>Release notes</b>");
    await expect(page.locator("#signed-update-install")).toBeDisabled();
    await page.locator("#update-download").click();
    await expect(page.locator("#signed-update-status")).toContainText("0.11.0 (beta)");
    expect(await page.evaluate(() => window.installId)).toBeUndefined();
    await page.locator("#signed-update-install").click();
    expect(await page.evaluate(() => window.installId)).toBe(3);
    await page.reload();
    await expect(page.locator("#update-notice")).toHaveText("Review last update");
});

test("failed download stays blocked and deferral survives restart", async ({ page }) => {
    await setup(page, true);
    await page.locator("#update-auto").check();
    await page.locator("#update-check").click();
    await page.locator("#update-download").click();
    await expect(page.locator("#signed-update-status")).toContainText("Invalid signature");
    await expect(page.locator("#signed-update-install")).toBeDisabled();
    await page.locator("#update-later").click();
    await page.reload();
    await expect(page.locator("#update-auto")).toBeChecked();
    expect(await page.evaluate(() => window.__fwWorkspaceMock.calls.some(
        c => c.command === "signed_update_check"
    ))).toBe(false);
});

async function updateCalls(page) {
    return page.evaluate(() => window.__fwWorkspaceMock.calls
        .filter(c => /^signed_update_(check|download|install)$/.test(c.command))
        .map(c => [c.command, c.args.channel]));
}

async function nativeStartup(page, first, offline = false) {
    await installWorkspaceMock(page, [], { updates: true });
    await page.addInitScript(({ first, offline }) => {
        window.__TAURI_INTERNALS__ = {};
        const record = { time: 1000, locale: "en" };
        window.__fwWorkspaceMock.handlers = {
            terms_record: ({action}) => action === "info" ? { version: "0.10.5", record: first ? null : record } : record,
            signed_update_check: ({channel}) => {
                if (offline) throw new Error("offline");
                return { manifest: { version: "0.11.0", channel, bytes: 512 }, notes: "Changes" };
            }
        };
    }, { first, offline });
    await page.goto("/");
}

test("startup shows a signed update without leaving Files or downloading", async ({page}) => {
    await page.setViewportSize({ width: 650, height: 700 });
    await nativeStartup(page, false);
    await expect(page.locator("#page-title")).toHaveText("Files");
    await expect(page.locator("#update-notice")).toBeInViewport();
    await page.locator("#update-notice").click();
    await expect(page.locator("#update-download")).toBeFocused();
    await expect(page.locator("#update-download")).toBeInViewport();
    expect(await updateCalls(page)).toEqual([["signed_update_check","stable"]]);
    await page.locator("#update-auto").uncheck();
    await page.reload();
    await page.locator('[data-page="settings"]').click();
    await expect(page.locator("#update-auto")).not.toBeChecked();
    expect(await updateCalls(page)).toEqual([]);
    await page.locator("#update-check").click();
    await expect(page.locator("#update-download")).toBeVisible();
    expect(await updateCalls(page)).toEqual([["signed_update_check","stable"]]);
});

for (const enabled of [true, false]) {
    test("first launch waits for welcome preferences, automatic checks " + enabled, async ({page}) => {
        await nativeStartup(page, true);
        const auto = page.locator("#welcome-update-auto");
        await expect(auto).toBeChecked();
        await auto.setChecked(enabled);
        await page.locator("#terms-agreement").check();
        await page.locator("#privacy-read").check();
        expect(await updateCalls(page)).toEqual([]);
        await page.getByText("Accept and continue").click();
        await expect(page.locator("#fw-guide")).toBeVisible();
        expect(await updateCalls(page)).toEqual(enabled ? [["signed_update_check","stable"]] : []);
    });
}

test("a failed startup check leaves file tools usable", async ({page}) => {
    await nativeStartup(page, false, true);
    await expect(page.locator("#signed-update-status")).toContainText("Could not check for updates");
    await expect(page.locator("#update-notice")).toBeHidden();
    await page.locator('[data-page="fileflow"]').click();
    await expect(page.locator("#fileflow-editor")).toBeEnabled();
    expect(await updateCalls(page)).toEqual([["signed_update_check","stable"]]);
});

test("no new version leaves Files open without a notification on each launch", async ({page}) => {
    await installWorkspaceMock(page, [], { updates: true });
    await page.addInitScript(() => {
        window.__fwWorkspaceMock.handlers = { signed_update_check: () => null };
    });
    await page.goto("/");
    for (let launch = 0; launch < 2; launch++) {
        if (launch) await page.reload();
        await expect(page.locator("#signed-update-status")).toHaveText("No newer signed release found.");
        await expect(page.locator("#update-notice")).toBeHidden();
        await expect(page.locator("#explorer-view")).toBeVisible();
        expect(await updateCalls(page)).toEqual([["signed_update_check","stable"]]);
    }
});

test("Turkish reminder resumes after 24 hours and keeps the selected channel", async ({page}) => {
    await page.clock.install();
    await page.addInitScript(() => {
        localStorage.setItem("fileworks.legal.locale", "tr");
        localStorage.setItem("fileworks.update.channel", "beta");
    });
    await nativeStartup(page, false);
    await expect(page.locator("#update-notice")).toContainText("0.11.0");
    await page.locator("#update-notice").click();
    await expect(page.locator("#signed-update-panel")).toContainText("Açılışta GitHub’da güncelleme ara");
    await page.locator("#update-later").click();
    await page.reload();
    await expect(page.locator("#page-title")).toHaveText("Dosyalar");
    await expect(page.locator("#update-notice")).toBeHidden();
    expect(await updateCalls(page)).toEqual([]);
    await page.clock.fastForward(25 * 60 * 60 * 1000);
    await page.reload();
    await expect(page.locator("#update-notice")).toBeVisible();
    expect(await updateCalls(page)).toEqual([["signed_update_check","beta"]]);
});
