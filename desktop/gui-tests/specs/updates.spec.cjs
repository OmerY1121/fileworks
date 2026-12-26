"use strict";
const { test, expect } = require("../fixtures.cjs");
const { installWorkspaceMock } = require("../workspace-mock.cjs");

async function setup(page, failed = false) {
    await installWorkspaceMock(page, [], { updates: true, plan: "Free" });
    await page.goto("/");
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await expect(page.locator("#update-check")).toBeVisible();
    await page.evaluate(failed => {
        const core = window.__TAURI__.core;
        const invoke = core.invoke;
        core.Channel = class {};
        core.invoke = async (command, args) => {
            const manifest = { version: "0.11.0", channel: args?.channel, bytes: 512, sha256: "test" };
            if (command === "signed_update_check") {
                return { manifest, notes: "<b>Release notes</b>" };
            }
            if (command === "signed_update_download") {
                args.progress.onmessage(512);
                if (failed) throw new Error("Invalid signature");
                return { id: 3, manifest };
            }
            if (command === "signed_update_install") {
                window.installId = args.id;
                return { launched: true };
            }
            return invoke(command, args);
        };
    }, failed);
}

test("Free can review release notes, download and explicitly install", async ({ page }) => {
    await setup(page);
    await expect(page.locator("#update-auto")).not.toBeChecked();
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
