"use strict";
const { test, expect } = require("../fixtures.cjs");
async function open(page, partial = false) {
    await page.addInitScript(partial => {
        window.__mapCalls = [];
        window.__TAURI__ = { core: { async invoke(command, args = {}) {
            window.__mapCalls.push({command,args});
            switch(command) {
                case "app_version": return "0.7.1";
                case "home_directory": return "/data";
                case "startup_location": return null;
                case "list_directory": return {path:args.path,parent:null,entries:[],skipped:0};
                case "list_operation_history": return [];
                case "storage_volume_page": return {total:0,offset:0,volumes:[]};
                case "storage_scan_directory": return {jobId:args.jobId,root:args.root,complete:!partial,completion:partial?"EntryLimitReached":"Finished",logicalBytes:"4096",fileCount:4,directoryCount:2,emptyDirectoryCount:0};
                case "storage_scope_summary": return {displayPath:"/data",parentIndex:null,logicalBytes:"4096",fileCount:"4",directFileCount:"3",childDirectoryCount:1,complete:!partial};
                case "storage_scope_page": return [];
                case "storage_clear_scan": return true;
                case "storage_treemap": {
                    const dir = {kind:"Directory",directoryIndex:1,fileIndex:null,name:"Child",displayPath:"/data/Child",category:null,logicalBytes:"2048",entryCount:1,rect:{x:0,y:0,width:.5,height:1}};
                    const file = {kind:"File",directoryIndex:null,fileIndex:2,name:"a.txt",displayPath:"/data/a.txt",category:"Document",logicalBytes:"1024",entryCount:1,rect:{x:.5,y:0,width:.5,height:.5}};
                    const other = {kind:"Other",directoryIndex:null,fileIndex:null,name:null,displayPath:null,category:null,logicalBytes:"1024",entryCount:2,rect:{x:.5,y:.5,width:.5,height:.5}};
                    return args.scope === null ? {directoryIndex:null,displayRoot:"/data",complete:!partial,logicalBytes:"4096",totalEntries:5,zeroSizeEntries:1,groupedEntries:2,categories:[{category:"Document",fileCount:"4",logicalBytes:"4096"}],tiles:[dir,file,other]} : {directoryIndex:1,displayRoot:"/data/Child",complete:!partial,logicalBytes:"2048",totalEntries:1,zeroSizeEntries:0,groupedEntries:0,categories:[{category:"Document",fileCount:"1",logicalBytes:"2048"}],tiles:[{...file,displayPath:"/data/Child/a.txt",logicalBytes:"2048",rect:{x:0,y:0,width:1,height:1}}]};
                }
                default: return null;
            }
        } }, dialog:{open:async()=>"/data"} };
    }, partial);
    await page.goto("/");
    await page.getByRole("button",{name:"Storage Studio",exact:true}).click();
    return page.locator("#storage-studio-view");
}
async function scan(view) {
    await view.getByRole("button",{name:"Disk Analyzer",exact:true}).click();
    await view.getByLabel("Directory path").fill("/data");
    await view.getByRole("button",{name:"Start scan"}).click();
    await expect(view.getByRole("button",{name:"Clear scan",exact:true})).toBeEnabled();
    await view.getByRole("button",{name:"Back to overview"}).click();
    await view.getByRole("button",{name:"Interactive Treemap",exact:true}).click();
    await expect(view.locator(".fw-treemap-chart rect")).toHaveCount(3);
}
test("treemap requires a scan and links to Disk Analyzer",async({page})=>{
    const view=await open(page);
    await view.getByRole("button",{name:"Interactive Treemap",exact:true}).click();
    await expect(view.getByText("Start a directory scan in Disk Analyzer first.")).toBeVisible();
    expect(await page.evaluate(()=>window.__mapCalls.some(c=>c.command==="storage_treemap"))).toBe(false);
    await view.getByRole("button",{name:"Open Disk Analyzer"}).click();
    await expect(view.locator(".fw-storage-panel-title")).toHaveText("Disk Analyzer");
});
test("indexed navigation and tile-limit changes reuse the same scan",async({page})=>{
    const view=await open(page); await scan(view);
    await view.locator(".fw-treemap-directory rect").click();
    await expect(view.getByText("/data/Child",{exact:true})).toBeVisible();
    await view.getByLabel("Tile limit").selectOption("128");
    await expect(view.getByRole("button",{name:"Refresh map"})).toBeEnabled();
    await view.getByRole("button",{name:"Parent folder"}).click();
    await expect(view.locator(".fw-treemap-chart rect")).toHaveCount(3);
    const calls=await page.evaluate(()=>window.__mapCalls.filter(c=>c.command==="storage_treemap"));
    expect(calls.map(c=>c.args.scope)).toEqual([null,1,1,null]);
    expect(calls[2].args.maxTiles).toBe(128);
    expect(new Set(calls.map(c=>c.args.jobId)).size).toBe(1);
});
test("keyboard file details and grouped/zero-size warnings are visible",async({page})=>{
    const view=await open(page,true); await scan(view);
    await expect(view.getByText("Incomplete scan: the map shows partial results only.")).toBeVisible();
    await expect(view.getByText(/1 zero-size entries/)).toBeVisible();
    await expect(view.getByText(/2 entries are grouped into Other/)).toBeVisible();
    const file=view.getByRole("button",{name:/Details: a.txt/}); await file.focus(); await page.keyboard.press("Enter");
    await expect(view.locator(".fw-treemap-detail")).toContainText("/data/a.txt");
    await expect(view.locator(".fw-treemap-detail")).toContainText("25.0%");
});
test("clearing the shared scan removes the map",async({page})=>{
    const view=await open(page); await scan(view);
    await view.getByRole("button",{name:"Open Disk Analyzer"}).click();
    await view.getByRole("button",{name:"Clear scan",exact:true}).click();
    await expect(view.getByText("Scan cleared.")).toBeVisible();
    await view.getByRole("button",{name:"Back to overview"}).click();
    await view.getByRole("button",{name:"Interactive Treemap",exact:true}).click();
    await expect(view.getByText("Start a directory scan in Disk Analyzer first.")).toBeVisible();
    await expect(view.locator(".fw-treemap-chart")).toHaveCount(0);
});
