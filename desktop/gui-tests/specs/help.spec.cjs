"use strict";
const {test,expect} = require("../fixtures.cjs");
const {installWorkspaceMock} = require("../workspace-mock.cjs");

async function open(page, first = false) {
    await installWorkspaceMock(page);
    await page.addInitScript(first => {
        window.__TAURI_INTERNALS__ = {};
        window.actions = [];
        window.__fwWorkspaceMock.handlers = {
            terms_record: ({action, input}) => {
                window.actions.push(action);
                const receipt = {version:"0.10.5",time:1000,locale:input || "en"};
                if (action === "info") return {version:receipt.version,record:first ? null : receipt};
                if (action === "accept") return receipt;
                if (action === "notices") return "Component list";
                throw new Error(action);
            }
        };
    }, first);
    await page.goto("/");
}
test("first use separates notice and agreement, supports Turkish and prevents dismissal",async ({page})=>{
    await open(page,true);
    const dialog = page.locator("#terms");
    await expect(dialog).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(dialog).toBeVisible();
    await dialog.locator("select").selectOption("en");
    await expect(dialog.locator("summary")).toHaveCount(2);
    await expect(dialog.locator("details[open]")).toHaveCount(0);
    await dialog.locator("#privacy-read").check();
    await expect(dialog.getByText("Accept and continue")).toBeDisabled();
    await dialog.locator("select").selectOption("tr");
    const accept = dialog.getByText("Kabul et ve devam et");
    await expect(accept).toBeDisabled();
    await expect(dialog.locator("input:checked")).toHaveCount(0);
    await dialog.locator("summary").filter({hasText:"KVKK"}).click();
    await expect(dialog.locator("details[open] summary").first()).toHaveCSS("cursor", /ginger\.svg/);
    await expect(dialog.locator("details[open] p").first()).toHaveCSS("cursor", /ginger-text\.svg/);
    await expect(dialog.getByText(/KVKK m.11/)).toBeVisible();
    expect(await page.evaluate(()=>window.actions)).toEqual(["info"]);
    await dialog.locator("#terms-agreement").check();
    await expect(accept).toBeDisabled();
    await dialog.locator("#privacy-read").check();
    await expect(accept).toBeEnabled();
    await dialog.locator("#terms-agreement").uncheck();
    await expect(accept).toBeDisabled();
    await dialog.locator("#terms-agreement").check();
    await accept.click();
    await expect(dialog).not.toBeVisible();
    expect(await page.evaluate(()=>window.actions)).toContain("accept");
    const guide = page.locator("#fw-guide");
    await expect(guide).toBeVisible();
    await expect(guide.locator("h2")).toHaveText("FileWorks’e başlarken");
    await expect(guide.getByText("1 / 8",{exact:true})).toBeVisible();
    await page.keyboard.press("ArrowRight");
    await expect(guide.locator("h2")).toHaveText("İki klasörü yan yana açın");
    await guide.getByRole("combobox", {name:"Konu"}).selectOption({index: 3});
    await expect(guide.locator("h2")).toHaveText("Arşiv oluşturma ve açma");
    await guide.getByText("Atla",{exact:true}).click();
    await expect(guide).not.toBeVisible();
});
test("guide reopens from settings and supports buttons, arrows and Escape",async ({page})=>{
    await open(page);
    const guide = page.locator("#fw-guide");
    await expect(guide).not.toBeVisible();
    await page.getByRole("button",{name:"Settings",exact:true}).click();
    await expect(page.locator("#fw-support-email")).toHaveText("fileworks.support@gmail.com");
    await expect(page.getByRole("button",{name:"Copy email address"})).toBeVisible();
    const launch = page.getByRole("button",{name:"User guide",exact:true});
    await launch.click();
    const back = guide.getByRole("button",{name:/Back/});
    await expect(back).toBeDisabled();
    await expect(guide.locator("h2")).toHaveText("Getting started");
    await page.keyboard.press("ArrowRight");
    await expect(guide.locator("h2")).toHaveText("Open two folders side by side");
    await back.click();
    await expect(back).toBeDisabled();
    await page.keyboard.press("Escape");
    await expect(guide).not.toBeVisible();
    await launch.click();
    for (let i=1;i<8;i++) await guide.getByRole("button",{name:/Next/}).click();
    await expect(guide.getByText("8 / 8",{exact:true})).toBeVisible();
    await page.keyboard.press("ArrowLeft");
    await expect(guide.getByText("7 / 8",{exact:true})).toBeVisible();
    await page.keyboard.press("ArrowRight");
    await guide.getByRole("button",{name:"Done"}).click();
    await expect(guide).not.toBeVisible();
});
test("settings expose local terms, dependencies and feedback without a purchase flow",async ({page})=>{
    await open(page);
    await page.getByRole("button",{name:"Settings",exact:true}).click();
    await expect(page.locator("#support-controls output")).toContainText("fileworks-releases/issues");
    await page.getByText("Terms and privacy",{exact:true}).click();
    await page.locator("#terms summary").first().click();
    await page.getByText("Show dependencies").click();
    await expect(page.locator("#terms pre")).toHaveText("Component list");
    await page.keyboard.press("Escape");
    await expect(page.locator("#terms")).not.toBeVisible();
    expect(await page.evaluate(()=>window.actions)).toEqual(["info","notices"]);
});
