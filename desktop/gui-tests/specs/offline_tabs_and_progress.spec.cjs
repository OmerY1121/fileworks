"use strict";
const {test,expect}=require("../fixtures.cjs");
const {installWorkspaceMock}=require("../workspace-mock.cjs");

async function openTabs(page,paths,active){
    await installWorkspaceMock(page);
    await page.addInitScript(({paths,active})=>{
        localStorage.setItem("fw.restore","on");
        localStorage.setItem("fw.tabs.primary-panel",JSON.stringify(
            paths.map((path,i)=>({path,active:i===active,pinned:path.startsWith("Z:")}))));
        document.addEventListener("DOMContentLoaded",()=>{
            window.__fwWorkspaceMock.handlers={
                list_directory:({path})=>{
                    if(path.startsWith("Z:"))throw Error("Drive disconnected");
                    return {path,parent:null,skipped:0,entries:[]};
                }
            };
        },{once:true});
    },{paths,active});
    await page.goto("/");
}
const primary="#primary-panel";
const saved=page=>page.evaluate(()=>JSON.parse(localStorage.getItem("fw.tabs.primary-panel")));

test("keep a pinned offline tab when another folder opens",async({page})=>{
    await openTabs(page,["Z:\\Offline","D:\\Photos"],0);
    await expect(page.locator(primary+" .path-input")).toHaveValue("D:\\Photos");
    await expect.poll(()=>saved(page)).toEqual([
        {path:"Z:\\Offline",pinned:true,active:false},
        {path:"D:\\Photos",pinned:false,active:true}
    ]);
});

test("closing a tab skips an offline neighbor",async({page})=>{
    await openTabs(page,["D:\\Photos","Z:\\Offline","E:\\Work"],2);
    await expect(page.locator(primary+" .path-input")).toHaveValue("E:\\Work");
    await page.locator(primary).getByRole("button",{name:"Close tab",exact:true}).click();
    await expect(page.locator(primary+" .path-input")).toHaveValue("D:\\Photos");
    await expect.poll(async()=>(await saved(page)).map(t=>t.path)).toEqual(["D:\\Photos","Z:\\Offline"]);
});

test("clearing Basket discards errors from an earlier review",async({page})=>{
    await installWorkspaceMock(page);
    await page.goto("/");
    await page.evaluate(()=>{
        window.__fwWorkspaceMock.handlers={
            capture_source_identity:()=>new Promise((resolve,reject)=>{
                window.failCapture=()=>reject(Error("Old selection"));
            })
        };
    });
    await page.locator(primary+" .file-row").first().click();
    await page.locator(primary).getByRole("button",{name:"File actions",exact:true}).click();
    const dialog=page.locator("dialog.workspace-dialog[open]");
    await dialog.getByRole("button",{name:"Add to basket",exact:true}).click();
    await page.locator("#basket-button").click();
    await dialog.getByRole("button",{name:"Copy",exact:true}).click();
    await page.waitForFunction(()=>typeof window.failCapture==="function");
    await dialog.getByRole("button",{name:"Clear basket",exact:true}).click();
    await page.evaluate(async()=>{
        window.failCapture();
        await new Promise(resolve=>setTimeout(resolve,0));
    });
    await expect(dialog.getByRole("alert")).toHaveText("");
    await expect(dialog).toHaveAccessibleName("Basket");
    expect(await page.evaluate(()=>window.__fwWorkspaceMock.calls.some(c=>c.command==="execute_file_operation"))).toBe(false);
});

test("a stalled download returns to zero and its timer stops on finish",async({page})=>{
    await installWorkspaceMock(page);
    await page.goto("/");
    await page.clock.install();
    await page.locator(".transfer-button").click();
    await page.evaluate(()=>{
        window.sampleDownload=fwTransfers.track("Download","setup.exe","transfers",100000000);
    });
    await page.clock.runFor(500);
    await page.evaluate(()=>window.sampleDownload.report(1000000));
    const chart=page.locator("#transfer-shade .transfer-rate b");
    await page.clock.runFor(40);
    await expect(chart).toHaveText(/^[1-9].*MB\/s/);
    await page.clock.runFor(1700);
    await expect(chart).toHaveText(/^0 MB\/s$/);
    await page.evaluate(()=>window.sampleDownload.finish());
    await page.clock.runFor(1100);
    await expect(chart).toHaveCount(0);
});

test("unavailable shell startup cannot replace a pinned tab with home",async({page})=>{
    await installWorkspaceMock(page);
    await page.addInitScript(()=>{
        const offline="Z:\\Offline",work="D:\\Work";
        localStorage.setItem("fw.restore","on");
        localStorage.setItem("fw.tabs.primary-panel",JSON.stringify([
            {path:offline,pinned:true,active:true},{path:work,pinned:false,active:false}
        ]));
        window.__fwWorkspaceMock.handlers={
            startup_location:()=>({directory:offline,selected_name:null}),
            list_directory:({path})=>{
                if(path===offline)throw Error("Offline");
                return {path,parent:null,skipped:0,entries:[]};
            }
        };
    });
    await page.goto("/");
    await expect(page.locator(primary+" .path-input")).toHaveValue("D:\\Work");
    expect(await saved(page)).toEqual([
        {path:"Z:\\Offline",pinned:true,active:false},
        {path:"D:\\Work",pinned:false,active:true}
    ]);
});
