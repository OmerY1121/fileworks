"use strict";
const {test,expect}=require("../fixtures.cjs");
const {installWorkspaceMock}=require("../workspace-mock.cjs");
const button=(parent,name)=>parent.getByRole("button",{name,exact:true});
const main="#primary-panel";
const opened="dialog.workspace-dialog[open]";

async function files(page,count){
    await installWorkspaceMock(page);
    await page.addInitScript(()=>localStorage.setItem("fw.autoFolder","off"));
    await page.goto("/");
    await page.evaluate(n=>{
        window.__fwWorkspaceMock.handlers={
            list_directory:({path})=>({path,parent:null,skipped:0,
                entries:path.startsWith("D:")?[]:Array.from({length:n},(_,i)=>({
                    path:path+"\\doc"+i+".txt",name:"doc"+i+".txt",bytes:12,modified:12,kind:"file"
                }))}),
            capture_source_identity:({source})=>"identity:"+source
        };
        return explorerPanels.primary.navigate("C:\\Documents");
    },count);
}
test("large folders retain selection and keyboard navigation across virtual windows",async({page})=>{
    await files(page,50000);
    const rows=page.locator(main+" .file-row");
    expect(await rows.count()).toBeLessThan(100);
    await rows.first().click();
    await page.keyboard.press("End");
    await expect(rows.last()).toHaveText(/doc49999\.txt/);
    await expect(rows.last()).toBeFocused();
    await rows.last().click({modifiers:["Shift"]});
    expect(await page.evaluate(()=>explorerPanels.primary.marked.size)).toBe(50000);
    await page.keyboard.press("Home");
    await expect(rows.first()).toHaveAttribute("aria-pressed","true");
    await expect(rows.first()).toHaveText(/doc0\.txt/);
});
test("recursive search reaches matches beyond 500 without rendering the full list",async({page})=>{
    await files(page,601);
    const d=page.locator(opened);
    await button(page.locator(main),"File actions").click();
    await button(d,"Search subfolders").click();
    await button(d,"Search").click();
    await expect(d).toContainText("601 matches");
    await expect(d.locator(".fw-members button")).toHaveCount(100);
    for(let i=0;i<6;i++)await button(d,"More results").click();
    await d.locator(".fw-members button").click();
    await expect(page.locator(main+" .file-row.selected")).toContainText("doc600.txt");
});
test("a reviewed batch can exceed 4096 without executing or rendering every queued job",async({page})=>{
    await files(page,4100);
    await page.evaluate(()=>byId("pause-queue").click());
    const rows=page.locator(main+" .file-row");
    await rows.first().click();
    await page.keyboard.press("End");
    await rows.last().click({modifiers:["Shift"]});
    await page.keyboard.press("Control+c");
    await expect(page.locator("#operation-message")).toContainText("Ready to paste");
    await page.keyboard.press("Control+v");
    const d=page.locator(opened);
    await d.getByLabel("Destination",{exact:true}).fill("D:\\Backup");
    await button(d,"Preview changes").click();
    await expect(d).toContainText("4100 planned");
    await button(d,"Add to queue").click();
    expect(await page.evaluate(()=>operationQueue.length)).toBe(4100);
    await expect(page.locator("#queue-list article")).toHaveCount(100);
    expect(await page.evaluate(()=>window.__fwWorkspaceMock.calls.some(c=>c.command==="execute_file_operation"))).toBe(false);
});
test("the folder size command and tab pinning affect only the selected folder and tab",async({page})=>{
    await files(page,1);
    await page.evaluate(()=>{
        window.__fwWorkspaceMock.handlers.list_directory=({path})=>({path,parent:null,skipped:0,entries:[
            {name:"Large",path:path+"\\Large",bytes:null,modified:0,kind:"directory"}]});
        window.__fwWorkspaceMock.handlers.workspace_action=({action})=>action==="size"?"5368709120":"";
        return explorerPanels.primary.navigate("C:\\Documents");
    });
    const panel=page.locator(main);
    await panel.locator(".file-row").click();
    await button(panel,"File actions").click();
    await button(page.locator(opened),"Show folder size").click();
    await expect(panel.locator(".file-size")).toHaveText("5 GB");
    await button(panel,"New tab").click();
    await button(panel,"Pin tab").click();
    await expect(button(panel,"Close tab")).toBeDisabled();
    await button(panel,"Unpin tab").click();
    await expect(button(panel,"Close tab")).toBeEnabled();
    expect(await page.evaluate(()=>localStorage.getItem("fw.tabs.primary-panel"))).toBeNull();
});
test("conflict comparison runs only on request and is invalidated when the target changes",async({page})=>{
    await installWorkspaceMock(page);
    await page.goto("/");
    await page.evaluate(()=>{
        window.__fwWorkspaceMock.handlers={capture_source_identity:()=>"snapshot"};
    });
    const row=page.locator(main+" .file-row").first();
    await row.click();
    await page.keyboard.press("Control+c");
    await expect(page.locator("#operation-message")).toContainText("Ready to paste");
    await page.keyboard.press("Control+v");
    const d=page.locator(opened);
    await d.getByLabel("Destination",{exact:true}).fill("D:\\Backup");
    await button(d,"Preview changes").click();
    await d.locator("summary").filter({hasText:"Compare with destination"}).click();
    const comparisons=()=>page.evaluate(()=>window.__fwWorkspaceMock.calls.filter(c=>c.command==="compare_file_contents").map(c=>c.args));
    expect(await comparisons()).toEqual([]);
    await button(d,"Compare contents").click();
    await expect(d).toContainText("Same contents");
    expect(await comparisons()).toEqual([{first:"C:\\Documents\\data.txt",second:"D:\\Backup\\data.txt"}]);
    await d.getByLabel("Destination",{exact:true}).fill("E:\\Other");
    await expect(d.locator(".fw-conflict")).toHaveCount(0);
    await expect(button(d,"Add to queue")).toBeDisabled();
});
test("restoring tabs tries all drives and moves a tab only after the other pane opens it",async({page})=>{
    await installWorkspaceMock(page);
    await page.addInitScript(()=>{
        localStorage.setItem("fw.restore","on");
        localStorage.setItem("fileworks.dualPane","true");
        localStorage.setItem("fw.tabs.primary-panel",JSON.stringify(["Z:","Y:","E:","D:"].map((drive,i)=>({
            path:drive+"\\Work",pinned:i<2,active:i===0
        }))));
        document.addEventListener("DOMContentLoaded",()=>{
            window.__fwWorkspaceMock.handlers={list_directory:({path})=>{
                if(/^[ZY]:/.test(path))throw Error("Offline");
                return {path,entries:[],skipped:0,parent:null};
            }};
        },{once:true});
    });
    await page.goto("/");
    await expect(page.locator(main+" .path-input")).toHaveValue("E:\\Work");
    await page.locator(main+" .folder-tabs button[aria-pressed=true]").dragTo(page.locator("#secondary-panel .file-list"));
    await expect(page.locator("#secondary-panel .path-input")).toHaveValue("E:\\Work");
    await expect(page.locator(main+" .path-input")).toHaveValue("D:\\Work");
    await expect(page.locator(main+" .folder-tabs [aria-pressed]")).toHaveCount(3);
    await page.evaluate(()=>byId("restore-tabs").click());
    expect(await page.evaluate(()=>localStorage.getItem("fw.tabs.primary-panel"))).toBeNull();
});
test("dragging tabs reorders the strip without displacing the active folder",async({page})=>{
    await installWorkspaceMock(page);
    await page.addInitScript(()=>{
        localStorage.setItem("fw.restore","on");
        localStorage.setItem("fw.tabs.primary-panel",JSON.stringify(["A","B","C"].map((name,i)=>({
            path:"C:\\"+name,pinned:i===2,active:i===0
        }))));
    });
    await page.goto("/");
    const tabs=page.locator(main+" .folder-tabs [aria-pressed]");
    await expect(tabs).toHaveCount(3);
    await tabs.nth(2).dragTo(tabs.first());
    await expect(tabs.first()).toHaveAttribute("title","C:\\C");
    await expect(page.locator(main+" .path-input")).toHaveValue("C:\\A");
    await tabs.first().click();
    await expect(page.locator(main+" .path-input")).toHaveValue("C:\\C");
    await expect(button(page.locator(main),"Close tab")).toBeDisabled();
});
