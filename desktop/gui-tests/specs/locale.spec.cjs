"use strict";
const {test,expect} = require("../fixtures.cjs");
const {installWorkspaceMock} = require("../workspace-mock.cjs");

test("Turkish workspace keeps command IDs, file data and preferences separate", async ({page}) => {
    await installWorkspaceMock(page);
    await page.goto("/");
    const go = id => page.locator('#navigation [data-page="' + id + '"]').click();
    await go("settings");
    await page.locator("#app-language").selectOption("tr");
    await expect(page.locator("#language-status")).toContainText("yeniden");
    await page.reload();
    await expect(page.locator("html")).toHaveAttribute("lang","tr");
    await expect(page.locator("#page-title")).toHaveText("Dosya Gezgini");
    expect(await page.evaluate(() => fwText("Source: {}", "C:\\Home\\Copy{}"))).toBe("Kaynak: C:\\Home\\Copy{}");
    await go("home");
    await page.locator("#dashboard-search").fill("İşlem");
    await expect(page.locator("#dashboard-status")).toContainText("araç kullanılabilir");
    await go("storage-studio");
    await expect(page.locator("#storage-studio-view")).toContainText("Kurtarma Merkezi");
    await go("archive-studio");
    await expect(page.locator("#archive-studio-view")).toContainText("Arşiv oluştur");
    await go("compare-studio");
    await page.locator("#fw-cs-mode").selectOption("text");
    await expect(page.locator("#fw-cs-whitespace")).toHaveValue("Exact");
    await expect(page.locator("#fw-cs-whitespace")).toContainText("Tam eşleşme");
    await go("fileflow");
    await expect(page.locator("#fileflow-trigger")).toHaveValue("manual");
    await expect(page.locator("#fileflow-trigger")).toContainText("Elle");
    await go("delivery-guard");
    await expect(page.locator("#delivery-preview")).toHaveAttribute("aria-label","Teslim incelemesi");
    await go("settings");
    await expect(page.locator("#default-copy-policy")).toHaveValue("reject");
    await page.locator("#app-language").selectOption("en");
    await page.reload();
    await expect(page.locator("html")).toHaveAttribute("lang","en");
    await expect(page.locator("#page-title")).toHaveText("File Explorer");
});

test.describe("system language", () => {
    test.use({locale:"tr-TR"});
    test("Turkish default and explicit English override", async ({page}) => {
        await installWorkspaceMock(page);
        await page.goto("/");
        await expect(page.locator("#app-language")).toHaveValue("tr");
        await page.getByRole("button",{name:"Ayarlar",exact:true}).click();
        await page.locator("#app-language").selectOption("en");
        await page.reload();
        await expect(page.locator("#app-language")).toHaveValue("en");
    });
});
