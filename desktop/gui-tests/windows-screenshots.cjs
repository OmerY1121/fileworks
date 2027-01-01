"use strict";

// Capture the installed WebView2 client on the disposable Windows test VM.
// The two directories contain only local examples. No dialog commits a job.
const assert = require("node:assert/strict");
const path = require("node:path");
const fs = require("node:fs");
const {expect} = require("@playwright/test");

function prepareExamples() {
    assert.equal(process.platform, "win32");
    assert.equal(process.env.RUNNER_ENVIRONMENT, "github-hosted");
    assert.equal(process.env.GITHUB_ACTIONS, "true");
    const studio = path.join(process.env.SystemDrive + "\\", "Fileonaut Studio");
    fs.mkdirSync(studio);
    const left = path.join(studio, "Coast");
    const right = path.join(studio, "Archive");
    const out = path.resolve(__dirname, "../../windows-screens");
    fs.mkdirSync(out);
    for (const folder of [left,right]) fs.mkdirSync(folder);
    for (const name of ["Artwork","Exports","Photos"]) fs.mkdirSync(path.join(left,name));
    for (const name of ["2023","2024","2025","Design","Photography"]) fs.mkdirSync(path.join(right,name));
    const example = (folder,name,body) => fs.writeFileSync(path.join(folder,name),body,{flag:"wx"});
    example(left, "Brief.txt", "Coast\n\nLighthouse, sailboats and the harbor at sunset.\n");
    example(left, "Schedule.json", JSON.stringify({project:"Coast",location:"Harbor"},null,2));
    example(right, "Index.csv", "Project,Folder\nCoast,Photography\n");
    example(right, "Notes.txt", "Keep the originals in Photography.\n");
    const pictures = ["Beach.png","Harbour.png","Lighthouse.png"];
    for (const [i,file] of ["128x128.png","256x256.png","icon.png"].entries()) {
        fs.copyFileSync(path.resolve(__dirname,"../src-tauri/icons",file),path.join(left,pictures[i]),fs.constants.COPYFILE_EXCL);
    }
    fs.copyFileSync(path.resolve(__dirname,"../ui/brand.svg"),path.join(left,"Layout.svg"));
    return {out, left, right, pictures};
}

async function capture(page) {
    const {out, left, right, pictures} = prepareExamples();
    await page.context().setOffline(false);
    await page.setViewportSize({width:1536,height:960});
    for (const lang of ["en","tr"]) {
        await page.evaluate(language=>{
            localStorage.setItem("fileworks.legal.locale",language);
            localStorage.setItem("fileworks.theme","dark");
            localStorage.setItem("fileworks.dualPane","true");
        },lang);
        await page.reload();
        await expect(page.locator("html")).toHaveAttribute("lang",lang);
        await expect(page.locator("#terms")).toBeHidden();
        await page.locator('.nav-button[data-page="explorer"]').click();
        for (const [id,folder,exampleName] of [["primary",left,"Brief.txt"],["secondary",right,"Index.csv"]]) {
            const panel=page.locator("#"+id+"-panel");
            const input=panel.locator(".path-input");
            await input.fill(folder);
            await input.press("Enter");
            await expect(panel.getByText(exampleName,{exact:true})).toBeVisible();
            await expect(input).toHaveValue(folder);
        }
        const primary=page.locator("#primary-panel");
        await primary.getByText("Brief.txt",{exact:true}).click();
        const shot=async name=>{
            await page.mouse.move(1,1);
            await page.evaluate(()=>document.fonts.ready);
            await page.screenshot({path:path.join(out,lang+"-"+name+".png"),animations:"disabled"});
        };
        await shot("dark");
        await page.locator('[data-file-operation="copy"]').click();
        await expect(page.locator("#copy-space")).toBeVisible();
        await shot("copy");
        await page.locator("#operation-cancel").click();
        for(let i=0;i<3 && await page.locator("html").getAttribute("data-theme")!=="light";i++){
            await page.locator("#theme-toggle").click();
        }
        await expect(page.locator("html")).toHaveAttribute("data-theme","light");
        await shot("light");
        for(const [i,name] of pictures.entries()){
            await primary.getByText(name,{exact:true}).click({modifiers:i?["Control"]:[]});
        }
        await page.locator('[data-file-operation="rename"]').click();
        const dialog=page.locator("dialog.workspace-dialog[open]");
        await dialog.locator("input").fill("Coast-");
        await dialog.getByRole("button",{name:/Preview changes|Değişiklikleri önizle/}).click();
        await expect(dialog.locator("tbody tr")).toHaveCount(3);
        await shot("rename");
        await page.keyboard.press("Escape");
        await expect(dialog).toBeHidden();
        await page.locator('.nav-button[data-page="fileflow"]').click();
        await expect(page.locator("#fileflow-mode")).toBeVisible();
        await shot("automation");
    }
}

module.exports = {capture, prepareExamples};
