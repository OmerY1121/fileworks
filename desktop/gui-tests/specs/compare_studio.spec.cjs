"use strict";
const {test,expect}=require("../fixtures.cjs");
async function open(page, options={}) {
    await page.addInitScript(options=>{
        const mock={calls:[],last:0,resolve:null};window.__compareMock=mock;
        const envelope=(kind,result)=>JSON.stringify({kind,result,progress:{}});
        const text={left_encoding:"Utf8",right_encoding:"Utf8",left_text:"é\n",right_text:"ö\n",left_lines:[{start:0,end:3}],right_lines:[{start:0,end:3}],line_edits:[{left:{start:0,end:1},right:{start:0,end:1}}],inline_edits:[{left:{start:0,end:2},right:{start:0,end:2}}]};
        window.__TAURI__={dialog:{open:async()=>"/picked",save:async()=>"/new.txt"},core:{async invoke(command,args={}){
            mock.calls.push({command,args});if(args.jobId&&command!=="compare_studio_cancel")mock.last=args.jobId;
            switch(command){
            case "license_status":return "Beta";
            case "app_version":return "0.8.0";
            case "home_directory":return "/data";
            case "list_directory":return {path:args.path,parent:null,entries:[],skipped:0};
            case "recycle_supported":return false;
            case "list_operation_history":return [];
            case "compare_studio_last_id":return mock.last;
            case "compare_studio_cancel":mock.resolve?.(envelope("file",{outcome:"Cancelled fixture"}));return true;
            case "compare_studio_run":{
                const r=JSON.parse(args.requestJson);if(options.pending)return new Promise(resolve=>{mock.resolve=resolve;});if(options.error)throw new Error("Fixture rejected");
                if(r.kind==="binary")return envelope(r.kind,{comparison:{outcome:"Different"},ranges:[{offset:7,length:2}]});
                if(r.kind==="rename")return envelope(r.kind,{matches:[{left_path:"old.txt",right_path:"new.txt"}],ambiguous:[],unmatched_left:[],unmatched_right:[]});
                if(r.kind==="folder")return envelope(r.kind,{summary:{left_only:60},entries:Array.from({length:60},(_,i)=>({relative_path:`file-${String(i).padStart(2,"0")}.txt`,outcome:i===59?"RightOnly":"LeftOnly",left_bytes:i,right_bytes:null}))});
                if(r.kind==="text")return envelope(r.kind,text);
                if(r.kind==="json")return envelope(r.kind,{differences:[{pointer:"/<img src=x>",change:"Added"}]});
                if(r.kind==="csv")return envelope(r.kind,{added_columns:["new"],removed_columns:[],rows:[{row:{Key:["1"]},change:"Modified",columns:["name"]}]});
                if(r.kind==="image")return envelope(r.kind,{left:{width:1,height:1},right:{width:1,height:1},metadata_changes:{},pixels:{total_pixels:1,different_pixels:1,max_channel_delta:65535,map:{width:1,height:1,rgba:options.badMap?[0]:[255,0,0,255]}}});
                return envelope(r.kind,{outcome:"Identical"});
            }
            case "compare_studio_merge_preview":{
                const r=JSON.parse(args.requestJson);let preview;
                if(r.kind==="text")preview={conflict_count:1,chunks:[{Conflict:{id:0,base:"base",local:"local",incoming:"incoming"}}]};
                else if(r.kind==="multi")preview={sources:r.sources,summary:{unresolved:r.choices?.["a.txt"]===1?0:1},entries:[{relative_path:"a.txt",kind:"ContentConflict",proposal:r.choices?.["a.txt"]===1?{CopyFile:{source_index:1}}:"Unresolved",candidates:[{source_index:0,kind:"File"},{source_index:1,kind:"File"}]}]};
                else preview={summary:{copies:1},entries:[{relative_path:"new.txt",action:{CopyFile:{source:"Left",replace:false}}}]};
                return JSON.stringify({session_id:args.jobId,kind:r.kind,preview});
            }
            case "compare_studio_merge_prepare":return JSON.stringify({session_id:args.sessionId,plan_id:args.jobId,executable:!options.blocked,requires_original_retention:Boolean(options.retain),operations:options.retain?[{DeleteFile:{destination:"/right/old.txt",expected_destination:{}}}]:[{WriteNewUtf8:{destination:"/new.txt",contents:"local"}}]});
            case "compare_studio_merge_execute_volumes":
            case "compare_studio_merge_execute":return JSON.stringify({completed:true,created_count:1,checkpoint_directory:"/data/fileworks-checkpoint-1",failure:null});
            case "compare_studio_merge_rollback":return JSON.stringify({completed:true,created_count:0,rollback_error:null});
            case "compare_studio_merge_close":return null;
            case "compare_studio_capture_baseline":case "compare_studio_load_baseline":return 2;
            case "compare_studio_save_baseline":return null;
            case "compare_studio_inspect_checkpoint":return JSON.stringify({status:"NeedsManualReview"});
            case "compare_studio_recover_volume":return JSON.stringify("Retained");
            case "compare_studio_restore_original":return JSON.stringify({status:"Restored"});
            case "compare_studio_restore_preserving_replacement":return JSON.stringify("Restored");
            default:return null;
            }
        }}};
    },options);
    await page.goto("/");await page.getByRole("button",{name:"Compare and merge",exact:true}).click();return page.locator("#compare-studio-view");
}
async function pair(view,kind){await view.getByLabel("Comparison type").selectOption(kind);const dir=["folder","rename","sync"].includes(kind)?"directory":"file";await view.getByLabel(`Left ${dir}`,{exact:true}).fill("/left");await view.getByLabel(`Right ${dir}`,{exact:true}).fill("/right");}
async function calls(page,command){return page.evaluate(command=>window.__compareMock.calls.filter(c=>c.command===command),command);}
async function textMerge(view){await view.getByLabel("Comparison type").selectOption("merge-text");for(const [label,value] of [["Base file","/base"],["Local file","/local"],["Incoming file","/incoming"],["New UTF-8 output file","/new.txt"]])await view.getByLabel(label,{exact:true}).fill(value);await view.getByRole("button",{name:"Preview merge / sync"}).click();await view.getByLabel("Conflict 0 resolution").selectOption("Local");await view.getByRole("button",{name:"Prepare operation plan"}).click();await expect(view.getByText("Reviewed operation plan")).toBeVisible();}
test("browser preview keeps legacy Compare and new Studio separate",async({page})=>{await page.goto("/");await page.getByRole("button",{name:"Compare and merge",exact:true}).click();await expect(page.locator("#compare-studio-view")).toBeVisible();await expect(page.locator("#compare-studio-view").getByRole("button",{name:"Compare",exact:true})).toBeDisabled();await page.locator('[data-page="compare"]').click();await expect(page.locator("#compare-form")).toBeVisible();});
test("file comparison sends paths selected independently",async({page})=>{const v=await open(page);await pair(v,"file");await v.getByRole("button",{name:"Compare",exact:true}).click();await expect(v.getByText("Comparison complete.")).toBeVisible();expect(JSON.parse((await calls(page,"compare_studio_run"))[0].args.requestJson)).toEqual({kind:"file",left:"/left",right:"/right",metadata:false});});
test("folder pagination, filter and sort keep rendered rows bounded",async({page})=>{const v=await open(page);await pair(v,"folder");await v.getByRole("button",{name:"Compare",exact:true}).click();await expect(v.locator("tbody tr")).toHaveCount(50);await v.getByRole("button",{name:"Next page"}).click();await expect(v.locator("tbody tr")).toHaveCount(10);await v.getByLabel("Folder outcome").selectOption("RightOnly");await v.getByRole("button",{name:"Apply filter"}).click();await expect(v.locator("tbody tr")).toHaveCount(1);await expect(v.getByText("file-59.txt",{exact:true})).toBeVisible();});
test("text diff handles UTF-8 byte offsets and sends options",async({page})=>{const v=await open(page);await pair(v,"text");await v.getByLabel("Inline differences").selectOption("Word");await v.getByRole("button",{name:"Compare",exact:true}).click();await expect(v.getByText("é",{exact:true}).first()).toBeVisible();await expect(v.getByText("ö",{exact:true}).first()).toBeVisible();expect(JSON.parse((await calls(page,"compare_studio_run"))[0].args.requestJson).detail).toBe("Word");});
test("JSON pointer is displayed as text, never markup",async({page})=>{const v=await open(page);await pair(v,"json");await v.getByRole("button",{name:"Compare",exact:true}).click();await expect(v.getByText("/<img src=x>",{exact:true})).toBeVisible();await expect(v.locator("img")).toHaveCount(0);});
test("CSV submits key columns and renders row changes",async({page})=>{const v=await open(page);await pair(v,"csv");await v.getByLabel("Key columns (one header per line)").fill("id\nname");await v.getByRole("button",{name:"Compare",exact:true}).click();await expect(v.getByText("Modified",{exact:true})).toBeVisible();expect(JSON.parse((await calls(page,"compare_studio_run"))[0].args.requestJson).key_columns).toEqual(["id","name"]);});
test("image difference map displays verified RGBA pixels",async({page})=>{const v=await open(page);await pair(v,"image");await v.getByRole("button",{name:"Compare",exact:true}).click();const c=v.getByRole("img",{name:"Image difference map"});await expect(c).toBeVisible();expect(await c.evaluate(c=>Array.from(c.getContext("2d").getImageData(0,0,1,1).data))).toEqual([255,0,0,255]);});
test("invalid difference map is rejected",async({page})=>{const v=await open(page,{badMap:true});await pair(v,"image");await v.getByRole("button",{name:"Compare",exact:true}).click();await expect(v.getByRole("status")).toHaveText("Invalid difference map");await expect(v.locator("canvas")).toHaveCount(0);});
test("text merge requires explicit approval and supports rollback",async({page})=>{const v=await open(page);await textMerge(v);const execute=v.getByRole("button",{name:"Execute approved plan"});await expect(execute).toBeDisabled();expect(JSON.parse((await calls(page,"compare_studio_merge_prepare"))[0].args.resolutionsJson)).toEqual([{conflict_id:0,choice:"Local"}]);await v.getByLabel(/I reviewed the complete operation plan/).check();page.once("dialog",d=>d.accept());await execute.click();await expect(v.getByText("Execution receipt",{exact:true})).toBeVisible();page.once("dialog",d=>d.accept());await v.getByRole("button",{name:"Rollback created files"}).click();await expect(v.getByText("Rollback receipt",{exact:true})).toBeVisible();expect((await calls(page,"compare_studio_merge_execute"))[0].args.confirmed).toBe(true);});
test("non-executable plan never exposes an enabled execute button",async({page})=>{const v=await open(page,{blocked:true});await textMerge(v);await expect(v.getByText(/Execution blocked:/)).toBeVisible();await expect(v.getByRole("button",{name:"Execute approved plan"})).toBeHidden();expect(await calls(page,"compare_studio_merge_execute")).toHaveLength(0);});
test("multi-source selections close stale preview before creating a new one",async({page})=>{const v=await open(page);await v.getByLabel("Comparison type").selectOption("multi");await v.getByLabel("Source directories (one absolute path per line)").fill("/a\n/b");await v.getByLabel("Empty destination directory",{exact:true}).fill("/out");await v.getByRole("button",{name:"Preview merge / sync"}).click();await v.getByLabel("Source for a.txt").selectOption("1");await v.getByRole("button",{name:"Apply source choices and preview again"}).click();await expect(v.getByText(/CopyFile/)).toBeVisible();const req=await calls(page,"compare_studio_merge_preview");expect(JSON.parse(req[1].args.requestJson).choices).toEqual({"a.txt":1});expect(await calls(page,"compare_studio_merge_close")).toHaveLength(1);});
test("sync baseline capture save load and preview use distinct jobs",async({page})=>{const v=await open(page);await pair(v,"sync");await v.getByLabel("Baseline name").fill("work");page.once("dialog",d=>d.accept());await v.getByRole("button",{name:"Capture baseline"}).click();await expect(v.getByRole("status")).toHaveText("Captured baseline: 2 entries.");await v.getByRole("button",{name:"Save baseline"}).click();await expect(v.getByRole("status")).toHaveText("Baseline saved.");await v.getByRole("button",{name:"Load baseline"}).click();await expect(v.getByRole("status")).toHaveText("Loaded baseline: 2 entries.");await v.getByLabel("Bidirectional synchronization").check();await v.getByLabel("Use captured or loaded baseline").check();await v.getByRole("button",{name:"Preview merge / sync"}).click();await expect(v.getByText("Preview ready. No files changed.")).toBeVisible();expect(JSON.parse((await calls(page,"compare_studio_merge_preview"))[0].args.requestJson)).toMatchObject({bidirectional:true,use_baseline:true});});
test("active job cancellation does not launch another comparison",async({page})=>{const v=await open(page,{pending:true});await pair(v,"file");await v.getByRole("button",{name:"Compare",exact:true}).click();await expect(v.getByRole("button",{name:"Cancel",exact:true})).toBeEnabled();await expect(v.getByRole("button",{name:"Compare",exact:true})).toBeDisabled();await v.getByRole("button",{name:"Cancel",exact:true}).click();await expect(v.getByRole("button",{name:"Compare",exact:true})).toBeEnabled();expect((await calls(page,"compare_studio_cancel"))[0].args.jobId).toBe((await calls(page,"compare_studio_run"))[0].args.jobId);});
test("recovery requires explicit confirmation and does not restore on inspect",async({page})=>{const v=await open(page);await v.getByLabel("Comparison type").selectOption("recovery");await v.getByLabel("Checkpoint ID").fill("fileworks-checkpoint-1");await v.getByRole("button",{name:"Inspect checkpoint"}).click();await expect(v.getByText("Inspection complete. No files changed.")).toBeVisible();expect(await calls(page,"compare_studio_restore_original")).toHaveLength(0);await v.getByLabel("Operation index").fill("0");await v.getByLabel("Original destination file",{exact:true}).fill("/old.txt");page.once("dialog",d=>d.dismiss());await v.getByRole("button",{name:"Restore original to empty target"}).click();await expect(v.getByRole("status")).toHaveText("Recovery not approved.");expect(await calls(page,"compare_studio_restore_original")).toHaveLength(0);});
test("binary ranges show offsets and lengths",async({page})=>{const v=await open(page);await pair(v,"binary");await v.getByRole("button",{name:"Compare",exact:true}).click();await expect(v.getByRole("cell",{name:"7",exact:true})).toBeVisible();await expect(v.getByRole("cell",{name:"2",exact:true})).toBeVisible();});
test("rename report uses directory inputs and shows matches",async({page})=>{const v=await open(page);await pair(v,"rename");await v.getByRole("button",{name:"Compare",exact:true}).click();await expect(v.getByRole("cell").filter({hasText:"old.txt"})).toBeVisible();});
test("backend errors are displayed and the comparison can be retried",async({page})=>{const v=await open(page,{error:true});await pair(v,"file");await v.getByRole("button",{name:"Compare",exact:true}).click();await expect(v.getByRole("status")).toHaveText("Fixture rejected");await expect(v.getByRole("button",{name:"Compare",exact:true})).toBeEnabled();});

test("replacement recovery requires inspection and separate explicit approval",async({page})=>{
    const v=await open(page);
    await v.getByLabel("Comparison type").selectOption("recovery");
    const restore=v.getByRole("button",{name:"Restore original and retain replacement"});
    await expect(restore).toBeDisabled();
    await v.getByLabel("Checkpoint ID").fill("fileworks-checkpoint-1");
    await v.getByLabel("Operation index").fill("0");
    await v.getByLabel("Original destination file",{exact:true}).fill("/old.txt");
    await v.getByRole("button",{name:"Inspect checkpoint"}).click();
    await expect(restore).toBeEnabled();
    page.once("dialog",d=>d.dismiss());await restore.click();
    await expect(v.getByRole("status")).toHaveText("Recovery not approved.");
    expect(await calls(page,"compare_studio_restore_preserving_replacement")).toHaveLength(0);
    page.once("dialog",d=>d.accept());await restore.click();
    await expect(v.getByRole("status")).toHaveText("Recovery response received. Review result and retained files.");
    expect((await calls(page,"compare_studio_restore_preserving_replacement"))[0].args).toMatchObject({checkpointId:"fileworks-checkpoint-1",operationIndex:0,destination:"/old.txt",confirmed:true});
    expect(await calls(page,"compare_studio_restore_original")).toHaveLength(0);
    await expect(restore).toBeDisabled();
});


test("sync deletion is opt-in and requires explicit retention approval",async({page})=>{
    const v=await open(page,{retain:true});await pair(v,"sync");
    const deletions=v.getByLabel(/Propagate verified file deletions/);
    await expect(deletions).not.toBeChecked();
    await v.getByLabel("Bidirectional synchronization").check();
    await v.getByLabel("Use captured or loaded baseline").check();
    await deletions.check();
    await v.getByRole("button",{name:"Preview merge / sync"}).click();
    await v.getByRole("button",{name:"Prepare operation plan"}).click();
    const execute=v.getByRole("button",{name:"Execute approved plan"});
    await expect(execute).toBeDisabled();
    await expect(v.getByText(/original file objects are retained/)).toBeVisible();
    await v.getByLabel(/I reviewed the complete operation plan and approve replacement/).check();
    page.once("dialog",d=>d.dismiss());await execute.click();
    await expect(v.getByRole("status")).toHaveText("Execution not approved.");
    expect(await calls(page,"compare_studio_merge_execute")).toHaveLength(0);
    page.once("dialog",d=>d.accept());await execute.click();
    await expect(v.getByText("Execution receipt",{exact:true})).toBeVisible();
    expect((await calls(page,"compare_studio_merge_execute"))[0].args.retainOriginals).toBe(true);
    expect(JSON.parse((await calls(page,"compare_studio_merge_preview"))[0].args.requestJson).propagate_file_deletions).toBe(true);
});


test("baseline capture decline does not replace the common baseline",async({page})=>{
    const v=await open(page);await pair(v,"sync");
    page.once("dialog",d=>d.dismiss());
    await v.getByRole("button",{name:"Capture baseline"}).click();
    await expect(v.getByRole("status")).toHaveText("Baseline capture not approved.");
    expect(await calls(page,"compare_studio_capture_baseline")).toHaveLength(0);
});

test("multi-volume inspection uses the selected checkpoint without enabling legacy restore", async ({ page }) => {
    const view = await open(page);
    await view.getByLabel("Comparison type").selectOption("recovery");
    await view.getByLabel("Checkpoint ID").fill("fileworks-checkpoint-1");
    await view.getByLabel("Inspect multi-volume checkpoint").check();
    await view.getByRole("button", { name: "Inspect checkpoint" }).click();
    await expect(view.getByText("Inspection complete. No files changed.")).toBeVisible();
    expect((await calls(page, "compare_studio_inspect_checkpoint"))[0].args.multiVolume).toBe(true);
    await expect(view.getByRole("button", { name: "Restore original to empty target" })).toBeDisabled();
});

test("choosing additional volumes executes the reviewed sync through the volume command",async({page})=>{
    const view=await open(page);
    await pair(view,"sync");
    await view.getByLabel("Choose backup folders on additional volumes at execution").check();
    await view.getByRole("button",{name:"Preview merge / sync"}).click();
    await view.getByRole("button",{name:"Prepare operation plan"}).click();
    await view.getByLabel(/I reviewed the complete operation plan/).check();
    page.once("dialog", d=>d.accept());
    await view.getByRole("button",{name:"Execute approved plan"}).click();
    await expect(view.getByText("Execution receipt",{exact:true})).toBeVisible();
    expect(await calls(page,"compare_studio_merge_execute_volumes")).toHaveLength(1);
    expect(await calls(page,"compare_studio_merge_execute")).toHaveLength(0);
});
