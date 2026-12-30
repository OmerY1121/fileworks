"use strict";
const {test,expect} = require("../fixtures.cjs");
const {installWorkspaceMock} = require("../workspace-mock.cjs");

async function open(page, plan="Free", first=false, campaign=0) {
    await installWorkspaceMock(page);
    await page.addInitScript(({plan,first,campaign}) => {
        window.__TAURI_INTERNALS__ = {};
        const core = window.__TAURI__.core;
        const invoke = core.invoke;
        const betaEnd = campaign ? Math.floor(Date.now()/1000)+campaign : null;
        window.actions = [];
        core.invoke = async (name,args) => {
            if (name === "license_status") return plan;
            if (name !== "license_portal") return invoke(name,args);
            window.actions.push(args.action);
            const receipt = {version:"0.10.5-beta.85f5e01dcc53",time:1000,locale:"en"};
            switch (args.action) {
                case "info": return {plan,betaEnd,version:receipt.version,record:first ? null : receipt,server:"https://example.invalid"};
                case "sync":
                    if (campaign && Date.now() >= betaEnd*1000) {
                        plan = "Free";
                        throw new Error("offline");
                    }
                    return {plan};
                case "accept": return receipt;
                case "activate": plan = "Pro"; return {plan,paidUntil:Math.floor(Date.now()/1000)+86400};
                case "refresh":
                    if (campaign && Date.now() < betaEnd*1000) {
                        plan = "Beta";
                        return {plan,betaUntil:betaEnd};
                    }
                    plan = "Free"; return {plan};
                case "request": return {};
                case "devices": return {devices:["1234567890abcdef"]};
                case "recover": return {code:"private-code"};
                default: throw new Error(args.action);
            }
        };
    },{plan,first,campaign});
    await page.goto("/");
}
test("first use separates notice and agreement, supports Turkish and prevents dismissal",async ({page})=>{
    await open(page,"Free",true);
    const dialog = page.locator("#terms");
    await expect(dialog).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(dialog).toBeVisible();
    await dialog.locator("select").selectOption("en");
    await expect(dialog.locator("summary")).toHaveCount(3);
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
test("activation and refund update protected controls",async ({page})=>{
    await open(page);
    await page.getByRole("button",{name:"Settings",exact:true}).click();
    await page.getByLabel("Activation code").fill("sample");
    await page.getByRole("button",{name:"Activate",exact:true}).click();
    await expect(page.locator("#membership")).toContainText("Offline licence access until");
    await expect(page.locator("#fileflow-preview")).toBeEnabled();
    await expect(page.locator("#fw-cs-mode option[value=sync]")).toHaveJSProperty("disabled",false);
    await page.getByText("Check licence",{exact:true}).click();
    await expect(page.locator("#membership")).not.toContainText("Offline licence access until");
    await expect(page.locator("#delivery-full")).toBeDisabled();
    await expect(page.locator("#delivery-recover")).toBeEnabled();
    await expect(page.locator("#license-plan")).toHaveText("FileWorks Free");
});
test("verified transfer shows a replacement once",async ({page})=>{
    await open(page,"Personal");
    await page.getByRole("button",{name:"Settings",exact:true}).click();
    await page.getByText("Recovery and device transfer").click();
    await page.getByLabel("Transaction ID",{exact:false}).fill("txn_sample");
    await page.getByText("Send code",{exact:true}).click();
    await page.getByLabel("Verification code",{exact:false}).fill("proof");
    await page.getByText("Show devices",{exact:true}).click();
    await page.getByLabel("Device to retire").selectOption("1234567890abcdef");
    page.once("dialog", dialog=>dialog.accept());
    await page.getByText("Replace licence code",{exact:true}).click();
    await expect(page.getByText("private-code")).toBeVisible();
    await page.getByText("Hide",{exact:true}).click();
    await expect(page.getByText("private-code")).toHaveCount(0);
});
test("beta has no commercial prompts",async ({page})=>{
    await open(page,"Beta");
    await page.getByRole("button",{name:"Settings",exact:true}).click();
    await expect(page.locator("#membership")).toContainText("Free beta");
    await expect(page.locator("#membership output")).toHaveText("https://github.com/OmerY1121/fileworks-releases/issues/new/choose");
    await page.locator("#membership select").selectOption("tr");
    await expect(page.locator("#membership")).toContainText("GitHub’da öneriler ve hata bildirimleri herkese açıktır.");
    await expect(page.locator("#plan-link")).toBeHidden();
    await expect(page.locator("#membership input")).toHaveCount(0);
});
test("same install can renew beta, expire offline and accept a paid code",async ({page})=>{
    await page.clock.install();
    await open(page,"Free",false,3600);
    await page.getByRole("button",{name:"Settings",exact:true}).click();
    await expect(page.locator("#membership")).toContainText("Connect to activate");
    await expect(page.locator("#beta-notice")).toHaveText("Last day of beta · Activate beta");
    await page.getByText("Check beta",{exact:true}).click();
    await expect(page.locator("#license-plan")).toHaveText("FileWorks Beta");
    await expect(page.locator("#membership")).toContainText("Offline access until");
    await expect(page.locator("#beta-notice")).toHaveText("Last day of beta");
    await page.clock.fastForward(3602000);
    await expect(page.locator("#beta-notice")).toBeHidden();
    await expect(page.locator("#license-plan")).toHaveText("FileWorks Free");
    await expect(page.locator("#delivery-full")).toBeDisabled();
    await expect(page.locator("#membership")).not.toContainText("/sandbox");
    await page.getByLabel("Activation code").fill("sample");
    await page.getByRole("button",{name:"Activate",exact:true}).click();
    await expect(page.locator("#license-plan")).toHaveText("FileWorks Pro");
});

test("campaign countdown follows the shared end even without activation",async ({page})=>{
    const day = 86400;
    await page.clock.install();
    await open(page,"Free",false,56*day+120);
    const notice = page.locator("#beta-notice");
    await expect(notice).toHaveText("Beta · 57 days left · Activate beta");
    await notice.click();
    const label = page.locator("#beta-countdown");
    await expect(label).toBeVisible();
    await page.context().setOffline(true);
    const actions = await page.evaluate(()=>window.actions);
    await page.clock.fastForward(121000);
    await expect(label).toHaveText("Beta · 56 days left");
    expect(await page.evaluate(()=>window.actions)).toEqual(actions);
    await page.locator("#membership select").first().selectOption("tr");
    await expect(notice).toHaveText("Beta · 56 gün kaldı · Betayı etkinleştir");
    await expect(page.locator("#delivery-full")).toBeDisabled();
});
test("campaign starts at the shared timestamp while the app is open",async ({page})=>{
    await page.clock.install();
    await open(page,"Beta",false,60*86400+120);
    await page.getByRole("button",{name:"Settings",exact:true}).click();
    await expect(page.locator("#membership")).toContainText("Beta starts");
    await expect(page.locator("#beta-notice")).toBeHidden();
    await page.clock.fastForward(121000);
    await expect(page.locator("#beta-notice")).toHaveText("Beta · 60 days left");
    await expect(page.locator("#beta-countdown")).toHaveText("Beta · 60 days left");
});
