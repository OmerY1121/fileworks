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
