"use strict";
const { test, expect } = require("../fixtures.cjs");
const { installWorkspaceMock } = require("../workspace-mock.cjs");

for (const lang of ["tr","en"]) {
    test("all tools stay available offline without expiry in " + lang, async ({ page }) => {
        await installWorkspaceMock(page);
        await page.clock.install();
        await page.goto("/");
        await page.locator('#navigation [data-page="settings"]').click();
        await page.locator("#app-language").selectOption(lang);
        await page.reload();
        await page.context().setOffline(true);
        await page.clock.fastForward(1000 * 60 * 60 * 24 * 100);
        for (const id of ["fileflow-editor","fileflow-library","delivery-delta","delivery-full",
            "delivery-apply","delivery-verify","delivery-recover"]) {
            await expect(page.locator("#"+id)).toBeEnabled();
        }
        await expect(page.locator("#fw-cs-mode option:disabled")).toHaveCount(0);
        await expect(page.locator("#fw-cs-mode option[value=sync]")).toHaveCount(1);
        await expect(page.locator("#settings-view")).toContainText(lang === "tr" ? "GitHub sürümü ücretsizdir" : "Free on GitHub");
        await expect(page.locator("#settings-view")).toContainText(lang === "tr" ? "Microsoft Store’dan tek seferlik" : "one-time Microsoft Store purchase");
        await expect(page.locator("body")).not.toContainText(/FileFlow|Guardian|Delivery Guard|Compare Studio|Storage Studio|Archive Studio|File Passport|Recovery Vault|Kurtarma Kasası|Activate beta|Compare plans|Paketleri karşılaştır/i);
        expect(await page.evaluate(() => window.__fwWorkspaceMock.calls.map(c=>c.command)
            .filter(c => /licen[cs]e|activate|membership/.test(c)))).toEqual([]);
    });
}
