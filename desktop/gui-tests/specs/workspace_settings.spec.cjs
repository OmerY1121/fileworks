"use strict";
const {test,expect}=require("../fixtures.cjs");
async function openSettings(page){
    await page.goto("/"); await page.getByRole("button",{name:"Settings",exact:true}).click();
    return page.locator("#fw-workspace-settings");
}
test("scan preferences persist and reset after reload",async({page})=>{
    let view=await openSettings(page);
    await view.getByLabel("Include hidden entries").uncheck();
    await view.getByLabel("Excluded directory names (one per line)").fill("node_modules\ncache");
    await view.getByRole("button",{name:"Save scan preferences"}).click();
    await expect(view.getByText(/Saved locally/)).toBeVisible();
    view=await openSettings(page);
    await expect(view.getByLabel("Include hidden entries")).not.toBeChecked();
    await expect(view.getByLabel("Excluded directory names (one per line)")).toHaveValue("node_modules\ncache");
    await view.getByRole("button",{name:"Restore scan defaults"}).click();
    await expect(view.getByLabel("Include hidden entries")).toBeChecked();
});
test("invalid exclusions fail and community draft stays local",async({page})=>{
    const view=await openSettings(page);
    await view.getByLabel("Excluded directory names (one per line)").fill("../private");
    await view.getByRole("button",{name:"Save scan preferences"}).click();
    await expect(view.getByText(/Preferences not saved/)).toBeVisible();
    await view.getByLabel("Template",{exact:true}).selectOption("release");
    await view.getByRole("button",{name:"Generate draft"}).click();
    await expect(view.getByLabel("Draft to review and copy")).toHaveValue(/release announcement draft/);
});

for (const [lang, labels] of Object.entries({
    en: ["File changes", "Restore files", "File and folder sizes"],
    tr: ["Dosya değişiklikleri", "Dosyaları geri yükle", "Dosya ve klasör boyutları"]
})) {
    test(`settings shortcuts match their disk tool headings in ${lang}`, async ({page}) => {
        await page.addInitScript(language => localStorage.setItem("fileworks.legal.locale", language), lang);
        await page.goto("/");
        const settings = page.locator("#fw-workspace-settings");
        for (const label of labels) {
            await page.locator('#navigation [data-page="settings"]').click();
            await expect(settings).not.toContainText(/Guardian|FileFlow|Passport|Pasaport|Recovery Center/i);
            await settings.getByRole("button", {name:label, exact:true}).click();
            await expect(page.locator(".fw-storage-panel-title")).toHaveText(label);
        }
    });
}

test("legacy wildcard exclusions stay visible for correction", async ({page}) => {
    await page.addInitScript(() => localStorage.setItem("fileworks.storage.preferences.v1",
        JSON.stringify({includeHidden:false,excludedDirectoryNames:["private","cache*"]})));
    const view = await openSettings(page);
    const names = view.getByLabel("Excluded directory names (one per line)");
    await expect(names).toHaveValue("private\ncache*");
    await expect(view.getByLabel("Include hidden entries")).not.toBeChecked();
    await expect(view.locator("#fw-settings-status")).toContainText("Remove * and ?");
    await names.fill("private\ncache");
    await view.getByRole("button",{name:"Save scan preferences"}).click();
    await expect(view.locator("#fw-settings-status")).toContainText("Saved locally");
});
