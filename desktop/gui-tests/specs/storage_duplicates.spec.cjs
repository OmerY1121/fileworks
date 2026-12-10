"use strict";
const {test,expect}=require("../fixtures.cjs");
async function open(page, options={}){
    await page.addInitScript(options=>{
        const mock={calls:[],rejectScan:null};window.__dupMock=mock;
        window.__TAURI__={dialog:{open:async()=>"/data"},core:{async invoke(command,args={}){
            mock.calls.push({command,args});
            switch(command){
                case "app_version":return "0.7.0";
                case "home_directory":return "/data";
                case "list_directory":return {path:args.path,parent:null,entries:[],skipped:0};
                case "recycle_supported":return false;
                case "list_operation_history":return [];
                case "storage_volume_page":return {total:0,offset:0,volumes:[]};
                case "storage_scan_directory":return {jobId:args.jobId,root:args.root,complete:true,completion:"Finished",logicalBytes:"4096",fileCount:4,directoryCount:1,emptyDirectoryCount:0};
                case "storage_scope_summary":return {displayPath:"/data",parentIndex:null,logicalBytes:"4096",fileCount:"4",directFileCount:"4",childDirectoryCount:0,complete:true};
                case "storage_scope_page":return [];
                case "storage_clear_scan":return true;
                case "storage_scan_duplicates":if(options.pending)return new Promise((resolve,reject)=>{mock.rejectScan=reject;});return {jobId:args.jobId,complete:!options.partial,completion:options.partial?"EntryLimitReached":"Finished",hashAlgorithm:"BLAKE3",groupCount:1,independentCopies:3,scannedFiles:4,redundantLogicalBytes:"2048",physicalSavingsGuaranteed:false};
                case "storage_duplicate_group_page":return [{groupIndex:0,logicalBytes:"1024",contentHash:"abc",independentCopies:3,redundantLogicalBytes:"2048"}];
                case "storage_duplicate_copy_page":return [0,1,2].map(i=>({copyIndex:i,pathCount:i===0?2:1,firstDisplayPath:`/data/copy-${i}`,logicalBytes:"1024"}));
                case "storage_duplicate_path_page":return [{pathIndex:0,path:"/data/copy-0",displayPath:"/data/copy-0"},{pathIndex:1,path:"/data/alias",displayPath:"/data/alias"}];
                case "storage_cancel_duplicates":return true;
                case "storage_clear_duplicates":return true;
                default:return null;
            }
        }}};
    },options);
    await page.goto("/");await page.getByRole("button",{name:"Storage Studio",exact:true}).click();
    return page.locator("#storage-studio-view");
}
async function scan(view){
    await view.getByRole("button",{name:"Disk Analyzer",exact:true}).click();await view.getByLabel("Directory path").fill("/data");await view.getByRole("button",{name:"Start scan"}).click();await expect(view.getByRole("button",{name:"Clear scan",exact:true})).toBeEnabled();
    await view.getByRole("button",{name:"Back to overview"}).click();await view.getByRole("button",{name:"Duplicate Manager",exact:true}).click();await view.getByRole("button",{name:"Find exact duplicates"}).click();
}
test("duplicate scan requires a directory and exposes independent copies and aliases",async({page})=>{
    const view=await open(page);await view.getByRole("button",{name:"Duplicate Manager",exact:true}).click();await expect(view.getByRole("button",{name:"Find exact duplicates"})).toBeDisabled();await view.getByRole("button",{name:"Back to overview"}).click();await scan(view);
    await view.getByRole("button",{name:"View copies"}).click();await view.getByRole("button",{name:"View paths"}).first().click();await expect(view.getByText("/data/alias",{exact:true})).toBeVisible();
    const calls=await page.evaluate(()=>window.__dupMock.calls);const args=calls.find(c=>c.command==="storage_duplicate_path_page").args;expect(args).toMatchObject({groupIndex:0,copyIndex:0,offset:0,limit:50,directoryJobId:calls.find(c=>c.command==="storage_scan_directory").args.jobId});
});
test("selection keeps a copy, counts aliases and survives navigation",async({page})=>{
    const view=await open(page);await scan(view);await view.getByRole("button",{name:"View copies"}).click();await view.getByRole("checkbox",{name:"Select copy 1"}).check();await view.getByRole("checkbox",{name:"Select copy 2"}).check();await view.getByRole("checkbox",{name:"Select copy 3"}).click();await expect(view.getByRole("checkbox",{name:"Select copy 3"})).not.toBeChecked();await expect(view.getByText(/2 copies selected · 3\/4096 paths/)).toBeVisible();
    await view.getByRole("button",{name:"Back to overview"}).click();await view.getByRole("button",{name:"Duplicate Manager",exact:true}).click();await expect(view.getByText(/2 copies selected · 3\/4096 paths/)).toBeVisible();await view.getByRole("button",{name:"Clear duplicate report"}).click();await expect(view.getByText(/0 copies selected/)).toBeVisible();
    expect(await page.evaluate(()=>window.__dupMock.calls.some(c=>c.command.startsWith("storage_cleanup")||c.command.startsWith("storage_execute")))).toBe(false);
});
test("partial duplicate reports are readable but selection is disabled",async({page})=>{
    const view=await open(page,{partial:true});await scan(view);await expect(view.getByText("Incomplete duplicate scan. Cleanup selection is disabled.")).toBeVisible();await view.getByRole("button",{name:"View copies"}).click();await expect(view.getByRole("checkbox",{name:"Select copy 1"})).toBeDisabled();
});
test("cancellation waits for backend and directory clear removes duplicate report",async({page})=>{
    const view=await open(page,{pending:true});await scan(view);await view.getByRole("button",{name:"Cancel duplicate scan"}).click();await expect(view.getByText("Cancellation requested; waiting for scan to stop.")).toBeVisible();await expect(view.getByRole("button",{name:"Find exact duplicates"})).toBeDisabled();await page.evaluate(()=>window.__dupMock.rejectScan("Duplicate scan cancelled"));await expect(view.getByText("Duplicate scan cancelled",{exact:true})).toBeVisible();await view.getByRole("button",{name:"Open Disk Analyzer"}).click();await view.getByRole("button",{name:"Clear scan",exact:true}).click();await expect(view.getByText("Scan cleared.")).toBeVisible();await view.getByRole("button",{name:"Back to overview"}).click();await view.getByRole("button",{name:"Duplicate Manager",exact:true}).click();await expect(view.getByRole("button",{name:"Find exact duplicates"})).toBeDisabled();
});
