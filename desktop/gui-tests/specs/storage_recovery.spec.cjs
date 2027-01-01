"use strict";
const {test,expect}=require("../fixtures.cjs");
async function open(page, options={}){
    await page.addInitScript(options=>{
        const mock={calls:[],rejectScan:null,resolvePreview:null,resolveExecution:null};window.__cleanupMock=mock;
        window.__TAURI__={dialog:{open:async()=>"/data"},core:{async invoke(command,args={}){
            mock.calls.push({command,args});
            switch(command){
                case "app_version":return "0.8.0";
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
                case "storage_cleanup_preview":
                case "storage_prepare_cleanup_plan": {
                    const prepared=command==="storage_prepare_cleanup_plan",blocked=!!options.blocked;
                    const result={status:blocked?"blocked-by-guardian":"ready-for-review",source_scan_complete:true,ready_for_review:!blocked,selected_groups:1,selected_copies:1,selected_paths:2,requested_logical_bytes:"1024",verified_logical_bytes:blocked?"0":"1024",blocked_groups:blocked?1:0,physical_space_reclaimed:false,advisory_only:true,groups:[{group_index:0,selected_copy_indices:[0],selected_paths:["/data/copy-0","/data/alias"],selected_logical_bytes:"1024",retained_copy_verified:!blocked}],...(prepared?{plan_id:blocked?null:"cleanup-1"}:{})};
                    if(options.pendingPreview&&!prepared)return new Promise(resolve=>{mock.resolvePreview=()=>resolve(result);});
                    return result;
                }
                case "storage_cancel_cleanup_simulation":return true;
                case "storage_discard_cleanup_plan":return null;
                case "storage_execute_cleanup_plan": {
                    const items=[{source:"/data/copy-0",destination:"/vault/000000",operation_id:"op-a",completed:true,error:null},{source:"/data/alias",destination:"/vault/000001",operation_id:"op-b",completed:true,error:null}];
                    const result={status:options.pendingExecution?"cancelled":"completed",recovery_directory:"/vault",planned_paths:2,completed_paths:options.pendingExecution?1:2,remaining_paths:options.pendingExecution?1:0,permanent_deletion:false,physical_space_measured:false,physical_space_reclaimed:null,rescan_required:true,items:options.pendingExecution?items.slice(0,1):items};
                    if(options.pendingExecution)return new Promise(resolve=>{mock.resolveExecution=()=>resolve(result);});return result;
                }
                case "storage_cancel_cleanup_execution":return null;
                case "storage_cleanup_recovery_page":return {offset:args.offset,total:2,next_offset:null,items:[{operation_id:"op-a",original_path:"/data/copy-0",recovery_path:"/vault/000000",logical_bytes:"1024",started_at:123,status:"candidate",integrity_verified:false},{operation_id:"op-b",original_path:"/data/alias",recovery_path:"/vault/000001",logical_bytes:"1024",started_at:123,status:"original-occupied",integrity_verified:false}]};
                case "storage_restore_cleanup_move":return {completed:!options.journalFailure,operation_succeeded:true,journal_recorded:!options.journalFailure,original_operation_id:args.operationId,operation_id:"op-restore",error:null,journal_error:options.journalFailure?"disk full":null,rescan_required:true};
                default:return null;
            }
        }}};
    },options);
    await page.goto("/");await page.getByRole("button",{name:"Disk tools",exact:true}).click();
    return page.locator("#storage-studio-view");
}
async function scan(view){
    await view.getByRole("button",{name:"File and folder sizes",exact:true}).click();await view.getByLabel("Directory path").fill("/data");await view.getByRole("button",{name:"Start scan"}).click();await expect(view.getByRole("button",{name:"Clear scan",exact:true})).toBeEnabled();
    await view.getByRole("button",{name:"Back to overview"}).click();await view.getByRole("button",{name:"Duplicate files",exact:true}).click();await view.getByRole("button",{name:"Find exact duplicates"}).click();
}
async function selectAndOpen(view){
    await scan(view);await view.getByRole("button",{name:"View copies"}).click();await view.getByRole("checkbox",{name:"Select copy 1"}).check();await view.getByRole("button",{name:"Back to overview"}).click();await view.getByRole("button",{name:"Cleanup preview",exact:true}).click();
}
async function prepare(view){
    await view.getByRole("button",{name:"Run cleanup preview"}).click();const check=view.getByRole("checkbox",{name:"I reviewed the selected paths and logical size."});await expect(check).toBeEnabled();await expect(view.getByRole("button",{name:"Prepare reviewed plan"})).toBeDisabled();await check.check();await view.getByRole("button",{name:"Prepare reviewed plan"}).click();await expect(view.getByText("Prepared plan: cleanup-1",{exact:true})).toBeVisible();
}

async function preparedRecovery(page,options={}){
    const view=await open(page,options);await selectAndOpen(view);await prepare(view);await view.getByRole("button",{name:"Review and restore files"}).click();return view;
}
async function confirmExecution(view){
    const execute=view.getByRole("button",{name:"Move reviewed files to the recovery folder"});await expect(execute).toBeDisabled();await view.getByRole("checkbox",{name:"I confirm moving the reviewed paths to the recovery folder. This is not permanent deletion."}).check();await execute.click();
}
test("reviewed cleanup requires separate confirmation and invalidates old scan",async({page})=>{
    const view=await preparedRecovery(page);await confirmExecution(view);await expect(view.getByText("completed: 2/2 paths confirmed",{exact:true})).toBeVisible();await expect(view.getByRole("button",{name:"Move reviewed files to the recovery folder"})).toBeDisabled();
    const calls=await page.evaluate(()=>window.__cleanupMock.calls);expect(calls.filter(c=>c.command==="storage_execute_cleanup_plan").map(c=>c.args)).toEqual([{planId:"cleanup-1",confirmed:true}]);expect(calls.some(c=>c.command==="storage_discard_cleanup_plan")).toBe(false);
    await view.getByRole("button",{name:"Back to overview"}).click();await view.getByRole("button",{name:"File and folder sizes",exact:true}).click();await expect(view.getByRole("button",{name:"Clear scan",exact:true})).toBeDisabled();await expect(view.getByRole("button",{name:"Start scan"})).toBeEnabled();
});
test("cancelled execution waits for result and reports confirmed partial moves",async({page})=>{
    const view=await preparedRecovery(page,{pendingExecution:true});await confirmExecution(view);await view.getByRole("button",{name:"Cancel cleanup execution"}).click();await expect(view.locator(".fw-disk-status")).toContainText("Previously moved files remain");await expect(view.getByRole("button",{name:"Refresh recovery inventory"})).toBeDisabled();await page.evaluate(()=>window.__cleanupMock.resolveExecution());await expect(view.getByText("cancelled: 1/2 paths confirmed",{exact:true})).toBeVisible();await expect(view.locator(".fw-disk-status")).toContainText("1 not confirmed");
});
test("recovery inventory blocks occupied originals and requires restore confirmation",async({page})=>{
    const view=await open(page);await view.getByRole("button",{name:"Restore files",exact:true}).click();await view.getByRole("button",{name:"Refresh recovery inventory"}).click();await expect(view.getByRole("button",{name:"Select op-b"})).toBeDisabled();await view.getByRole("button",{name:"Select op-a"}).click();await expect(view.getByRole("button",{name:"Restore selected file"})).toBeDisabled();await view.getByRole("checkbox",{name:"I confirm restoring the selected file to its original location."}).check();await view.getByRole("button",{name:"Restore selected file"}).click();await expect(view.locator(".fw-disk-status")).toContainText("Restore completed and journaled");expect(await page.evaluate(()=>window.__cleanupMock.calls.find(c=>c.command==="storage_restore_cleanup_move").args)).toEqual({operationId:"op-a",confirmed:true});
});
test("restore journal failure does not display successful completion",async({page})=>{
    const view=await open(page,{journalFailure:true});await view.getByRole("button",{name:"Restore files",exact:true}).click();await view.getByRole("button",{name:"Refresh recovery inventory"}).click();await view.getByRole("button",{name:"Select op-a"}).click();await view.getByRole("checkbox",{name:"I confirm restoring the selected file to its original location."}).check();await view.getByRole("button",{name:"Restore selected file"}).click();await expect(view.locator(".fw-disk-status")).toContainText("Restore not fully confirmed");await expect(view.getByText("Restore operation: op-restore · Not fully confirmed",{exact:true})).toBeVisible();
});
