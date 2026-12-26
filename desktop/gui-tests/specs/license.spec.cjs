"use strict";
const { test, expect } = require("../fixtures.cjs");
const { installWorkspaceMock } = require("../workspace-mock.cjs");

for (const plan of ["Free", "Personal", "Pro", "Beta"]) {
    test("license controls for " + plan, async ({ page }) => {
        await installWorkspaceMock(page, [], { plan });
        await page.goto("/");
        await expect(page.locator("#license-plan")).toHaveText("FileWorks " + plan);
        const pro = plan === "Pro" || plan === "Beta";
        for (const id of ["fileflow-preview", "fileflow-save", "delivery-delta", "delivery-full"]) {
            await expect(page.locator("#" + id)).toBeEnabled({ enabled: pro });
        }
        for (const id of ["delivery-verify", "delivery-recover"]) {
            await expect(page.locator("#" + id)).toBeEnabled();
        }
        const mode = page.locator("#fw-cs-mode");
        for (const value of ["sync", "file", "recovery"]) {
            await expect(mode.locator('option[value="' + value + '"]')).toHaveJSProperty(
                "disabled", plan === "Free" && value === "sync"
            );
        }
    });
}
