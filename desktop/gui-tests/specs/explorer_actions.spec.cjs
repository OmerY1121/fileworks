"use strict";
const {test,expect}=require("../fixtures.cjs");
const {installWorkspaceMock}=require("../workspace-mock.cjs");
const primary="#primary-panel";
const row=page=>page.locator(primary+" .file-row");
const dialog=page=>page.locator("dialog.workspace-dialog[open]");
const btn=(root,name)=>root.getByRole("button",{name,exact:true});
const calls=(page,command)=>page.evaluate(cmd=>window.__fwWorkspaceMock.calls.filter(c=>c.command===cmd).map(c=>c.args),command);
test.beforeEach(async({page})=>{
    await installWorkspaceMock(page);
    await page.goto("/");
    await page.evaluate(()=>{
        window.__fwWorkspaceMock.handlers={
            list_directory:({path})=>({path,parent:null,skipped:0,entries:["b.txt","a.txt","photos"].map((name,i)=>({
                name,path:path+"\\"+name,kind:i===2?"directory":"file",bytes:3-i,modified:100+i
            }))}),
            capture_source_identity:({source})=>"snapshot:"+source,
            execute_file_operation:()=>({completed:true,message:"ok"}),
            workspace_action:({action,name})=> action==="known" ? "C:\\"+name : "",
            preview_bytes:()=>new TextEncoder().encode("<b>safe</b>").buffer,
            native_archive:()=>null
        };
    });
    await page.locator('#primary-panel [data-action="refresh"]').click();
    await expect(row(page)).toHaveCount(3);
});
test("sort, filter, preview and file association preserve the displayed target",async({page})=>{
    const panel=page.locator(primary);
    await btn(panel,"Name").click();
    await expect(row(page).first()).toContainText("a.txt");
    await btn(panel,"Size").click();
    await expect(row(page).first()).toContainText("photos");
    await btn(panel,"Modified").click();
    await expect(row(page).first()).toContainText("b.txt");
    await panel.getByRole("searchbox").fill("A.TXT");
    await expect(row(page)).toHaveCount(1);
    await row(page).dblclick();
    expect((await calls(page,"workspace_action")).at(-1)).toMatchObject({action:"open",path:"C:\\Documents\\a.txt"});
    await row(page).press("Space");
    await expect(dialog(page).locator("pre")).toHaveText("<b>safe</b>");
    await expect(dialog(page).locator("b")).toHaveCount(0);
    await expect(panel.locator(".file-row")).toHaveCSS("cursor",/ginger\.svg/);
    await expect(panel.getByRole("searchbox")).toHaveCSS("cursor",/ginger-text\.svg/);
});
test("quick access, tabs, new folder and show in Explorer",async({page})=>{
    const panel=page.locator(primary);
    await btn(panel,"New tab").click();
    await btn(panel,"Quick access").click();
    await btn(dialog(page),"Downloads").click();
    await expect(panel.locator(".path-input")).toHaveValue("C:\\downloads");
    await btn(panel,"Close tab").click();
    await expect(panel.locator(".path-input")).toHaveValue("C:\\Documents");
    await row(page).first().click({button:"right"});
    await btn(page,"Show in Explorer").click();
    expect((await calls(page,"workspace_action")).at(-1).action).toBe("reveal");
    await row(page).first().press("Control+Shift+n");
    await dialog(page).locator("input").fill("New");
    await btn(dialog(page),"Create folder").click();
    await expect(dialog(page)).toHaveCount(0);
    expect((await calls(page,"workspace_action")).at(-1)).toEqual({action:"mkdir",path:"C:\\Documents",name:"New"});
});
for(const [shortcut,action] of [["c","copy"],["x","move"]]){
    test("review and queue "+action+" with conflicts",async({page})=>{
        await row(page).first().click();
        await row(page).nth(1).click({modifiers:["Control"]});
        await row(page).nth(1).press("Control+"+shortcut);
        await expect(page.locator("#operation-message")).toContainText("Ready to paste");
        await row(page).nth(1).press("Control+v");
        const d=dialog(page);
        await d.getByLabel("Destination",{exact:true}).fill("D:\\Backup");
        await btn(d,"Preview changes").click();
        await expect(d.locator("pre")).toContainText("b (2).txt");
        expect(await calls(page,"execute_file_operation")).toHaveLength(0);
        await btn(d,"Add to queue").click();
        await expect.poll(async()=> (await calls(page,"execute_file_operation")).length).toBe(2);
        const result=await calls(page,"execute_file_operation");
        expect(result[0].request).toMatchObject({action,policy:"reject",destination:"D:\\Backup\\b (2).txt"});
    });
}
test("batch rename is previewed and undo requires confirmation",async({page})=>{
    await row(page).first().click();
    await row(page).nth(1).click({modifiers:["Control"]});
    await page.locator('[data-file-operation="rename"]').click();
    const d=dialog(page);
    await d.locator("input").fill("Trip-");
    await btn(d,"Preview changes").click();
    await expect(d.getByRole("columnheader")).toHaveText(["Old name","New name"]);
    await expect(d.locator("tbody tr").nth(1).locator("td").last()).toHaveText("Trip-002.txt");
    await d.locator("input").fill("Lake-");
    await expect(btn(d,"Add to queue")).toBeDisabled();
    await expect(d.locator("tbody")).not.toContainText("Trip-");
    await btn(d,"Cancel").click();
    await row(page).first().press("Control+z");
    await expect(page.locator("#recovery-action")).toHaveValue("undo-copy");
    await expect(page.locator("#execute-recovery")).toBeDisabled();
    expect(await calls(page,"run_history_action")).toHaveLength(0);
});
test("dragging between panes opens a review without executing",async({page})=>{
    await page.locator("#dual-toggle").click();
    await expect(page.locator("#secondary-panel .file-row")).toHaveCount(3);
    await row(page).first().dragTo(page.locator("#secondary-panel .file-list"));
    await expect(dialog(page).getByLabel("Destination",{exact:true})).toHaveValue("C:\\Documents");
    expect(await calls(page,"execute_file_operation")).toHaveLength(0);
});
test("native archive password confirmation blocks mismatches",async({page})=>{
    await row(page).first().click({button:"right"});
    await btn(page,"Create ZIP or 7Z").click();
    const d=dialog(page);
    await d.locator("select").selectOption("7z");
    await d.locator("input[type=password]").first().fill("fixture");
    await btn(d,"Create archive").click();
    await expect(d.getByRole("alert")).toHaveText("Passwords do not match.");
    expect(await calls(page,"native_archive")).toHaveLength(0);
    await d.locator("input[type=password]").last().fill("fixture");
    await btn(d,"Create archive").click();
    await expect(d).toHaveCount(0);
    expect((await calls(page,"native_archive"))[0].destination).toMatch(/\.7z$/);
});

test("folder merge only queues missing or renamed children",async({page})=>{
    await page.evaluate(()=>{
        const old=window.__fwWorkspaceMock.handlers.list_directory;
        window.__fwWorkspaceMock.handlers.list_directory=({path})=>path.endsWith("photos")
            ? {path,skipped:0,entries:[{name:"img.jpg",path:path+"\\img.jpg",kind:"file"}]}
            : old({path});
    });
    const src=row(page).last();
    await src.click();
    await src.press("Control+c");
    await src.press("Control+v");
    const d=dialog(page);
    await d.getByLabel("Destination",{exact:true}).fill("D:\\Backup");
    await d.locator("select").selectOption("merge");
    await btn(d,"Preview changes").click();
    await expect(d.locator("pre")).toContainText("D:\\Backup\\photos\\img (2).jpg");
    await d.locator("select").selectOption("skip");
    await expect(btn(d,"Add to queue")).toBeDisabled();
    expect(await calls(page,"execute_file_operation")).toHaveLength(0);
});

test("large text preview reads pages on demand and can go back",async({page})=>{
    await page.evaluate(()=>{
        const handlers=window.__fwWorkspaceMock.handlers;
        const listing=handlers.list_directory;
        handlers.list_directory=args=>{
            const result=listing(args);
            result.entries[0].bytes=524291;
            return result;
        };
        handlers.preview_bytes=({offset})=>offset===0
            ? new Uint8Array(524288).fill(65).buffer
            : new TextEncoder().encode("end").buffer;
    });
    await page.locator('#primary-panel [data-action="refresh"]').click();
    await row(page).first().click();
    await row(page).first().press("Space");
    const d=dialog(page);
    await btn(d,"Next page").click();
    await expect(d.locator("pre")).toHaveText("end");
    await expect(btn(d,"Next page")).toBeDisabled();
    await btn(d,"Previous page").click();
    await expect(btn(d,"Previous page")).toBeDisabled();
    expect((await calls(page,"preview_bytes")).map(x=>x.offset)).toEqual([0,524288,0]);
});

test("ZIP navigation only extracts the chosen member after confirmation",async({page})=>{
    await page.evaluate(()=>{
        window.__fwWorkspaceMock.handlers.list_directory=({path})=>({path,parent:null,skipped:0,
            entries:[{name:"demo.zip",path:path+"\\demo.zip",kind:"file",bytes:99,modified:10}]});
        window.__fwWorkspaceMock.handlers.archive_tool=({tool})=>tool.action==="list"?
            [{index:4,name:"docs/readme.txt",size:4,dir:false}]:[];
    });
    await page.locator('#primary-panel [data-action="refresh"]').click();
    await row(page).first().dblclick();
    await btn(dialog(page),"docs/").click();
    await dialog(page).getByText(/readme.txt/).click();
    expect(await calls(page,"archive_tool")).toHaveLength(1);
    await btn(dialog(page).last(),"Extract").click();
    await expect.poll(async()=> (await calls(page,"archive_tool")).length).toBe(2);
    expect((await calls(page,"archive_tool"))[1].tool).toMatchObject({action:"extract",index:4,name:"docs/readme.txt"});
});

test("folder properties only calculate size when requested",async({page})=>{
    await row(page).last().click({button:"right"});
    await btn(page,"Properties").click();
    expect((await calls(page,"workspace_action")).filter(c=>c.action==="size")).toHaveLength(0);
    await btn(dialog(page),"Calculate folder size").click();
    await expect.poll(async()=> (await calls(page,"workspace_action")).at(-1)?.action).toBe("size");
});
test("compression profile remembers settings but never the password",async({page})=>{
    await row(page).first().click({button:"right"});
    await btn(page,"Create ZIP or 7Z").click();
    const d=dialog(page);
    await d.locator("select").selectOption("7z");
    await d.getByRole("checkbox").check();
    await d.locator("input[type=password]").first().fill("fixture-only");
    await btn(d,"Save compression profile").click();
    await btn(d,"Cancel").click();
    await row(page).first().click({button:"right"});
    await btn(page,"Create ZIP or 7Z").click();
    await expect(d.locator("select")).toHaveValue("7z");
    await expect(d.getByRole("checkbox")).toBeChecked();
    await expect(d.locator("input[type=password]").first()).toHaveValue("");
});
test("split workflow only sends a request after explicit review",async({page})=>{
    await page.evaluate(()=>{window.__fwWorkspaceMock.handlers.archive_tool=()=>[];});
    await row(page).first().click({button:"right"});
    await btn(page,"Split into parts").click();
    const d=dialog(page);
    await d.getByRole("spinbutton").fill("5");
    expect(await calls(page,"archive_tool")).toHaveLength(0);
    await btn(d,"Split into parts").click();
    await expect(d).toHaveCount(0);
    expect((await calls(page,"archive_tool"))[0].tool).toMatchObject({action:"split",mib:5});
});

test("recursive filters return matching children without opening them",async({page})=>{
    await page.evaluate(()=>{
        window.__fwWorkspaceMock.handlers.list_directory=({path})=>({path,entries:[
            path.endsWith("photos")?{kind:"file",name:"one.png",bytes:1024,modified:100,path:path+"/one.png"}:
                {kind:"directory",name:"photos",path:path+"/photos"},
            {kind:"file",name:"other.txt",bytes:34,path:path+"/other.txt"}
        ]});
    });
    await row(page).first().click({button:"right"});
    await btn(page,"Search subfolders").click();
    const d=dialog(page);
    await d.getByLabel("Extensions").fill("png");
    await btn(d,"Search").click();
    await expect(d.locator(".fw-members button")).toHaveCount(1);
    await expect(d.locator(".fw-members")).toContainText("photos/one.png");
});
test("profiles restore format and sample the selection on demand",async({page})=>{
    await page.evaluate(()=>{window.__fwWorkspaceMock.handlers.archive_estimate=()=>1024;});
    await row(page).first().click({button:"right"});
    await btn(page,"Create ZIP or 7Z").click();
    const d=dialog(page);
    await d.getByText("Compression profiles",{exact:true}).click();
    await d.getByLabel("Profile name").fill("small");
    await btn(d,"Save profile").click();
    await d.locator("select").selectOption("7z");
    await btn(d,"small · zip").click();
    await expect(d.locator("select")).toHaveValue("zip");
    await btn(d,"Estimate size").click();
    await expect(d).toContainText("Sample estimate");
});
test("disk full allows explicit continuation with original identity",async({page})=>{
    await page.evaluate(()=>{
        let count=0;
        window.__fwWorkspaceMock.handlers.execute_file_operation=()=>{
            if(!count++)throw Error("Disk full. Free space and resume.");
            return {completed:true,message:"verified"};
        };
    });
    await row(page).first().click();
    await row(page).first().press("Control+c");
    await row(page).first().press("Control+v");
    const d=dialog(page);
    await d.getByLabel("Destination",{exact:true}).fill("D:\\Backup");
    await btn(d,"Preview changes").click();
    await btn(d,"Add to queue").click();
    const resume=page.locator("#queue-list button:not([hidden])").filter({hasText:"Resume transfer"});
    await expect(resume).toHaveCount(1);
    await resume.evaluate(el=>el.click());
    await expect.poll(async()=> (await calls(page,"execute_file_operation")).length).toBe(2);
    const [a,b]=await calls(page,"execute_file_operation");
    expect(a.request.resumable).toBe(true);
    expect(a.request).toEqual(b.request);
});

test("archive check reads only on request and reports a plain result",async({page})=>{
    await page.evaluate(()=>{
        window.__fwWorkspaceMock.handlers.list_directory=({path})=>({path,entries:[
            {name:"a.zip",path:path+"/a.zip",kind:"file",bytes:100,modified:20}
        ]});
        window.__fwWorkspaceMock.handlers.archive_tool=()=>[];
    });
    await page.locator('#primary-panel [data-action="refresh"]').click();
    await row(page).first().click({button:"right"});
    await btn(page,"Check archive").click();
    expect(await calls(page,"archive_tool")).toHaveLength(0);
    await btn(dialog(page),"Check archive").click();
    await expect(dialog(page).getByRole("status")).toContainText("No errors detected");
    expect((await calls(page,"archive_tool"))[0].tool.action).toBe("verify");
});

test("split ZIP sends the password only after explicit confirmation",async({page})=>{
    await page.evaluate(()=>{
        window.__fwWorkspaceMock.handlers.list_directory=({path})=>({path,entries:[
            {name:"file.z01",path:path+"/file.z01",kind:"file",bytes:16,modified:1}
        ]});
        window.__fwWorkspaceMock.handlers.archive_tool=()=>[];
    });
    await page.locator('#primary-panel [data-action="refresh"]').click();
    await row(page).first().dblclick();
    await dialog(page).locator('input[type=password]').fill("fixture");
    expect(await calls(page,"archive_tool")).toHaveLength(0);
    await btn(dialog(page),"Join parts").click();
    await expect(dialog(page)).toHaveCount(0);
    expect((await calls(page,"archive_tool"))[0].tool).toMatchObject({action:"combine",password:"fixture"});
});

test("damaged ZIP recovery requires approval and lists recovered files",async({page})=>{
    await page.evaluate(()=>{
        window.__fwWorkspaceMock.handlers.list_directory=({path})=>({path,entries:[
            {name:"broken.zip",path:path+"/broken.zip",kind:"file",bytes:128,modified:1}
        ]});
        window.__fwWorkspaceMock.handlers.archive_tool=()=>[{name:"good.txt"}];
    });
    await page.locator('#primary-panel [data-action="refresh"]').click();
    await row(page).first().click({button:"right"});
    await btn(page,"Recover readable ZIP files").click();
    expect(await calls(page,"archive_tool")).toHaveLength(0);
    await btn(dialog(page),"Recover readable ZIP files").click();
    await expect(dialog(page)).toContainText("good.txt");
    const [{tool}]=await calls(page,"archive_tool");
    expect(tool.action).toBe("salvage");
    expect(tool.destination).toMatch(/broken.zip.recovered$/);
});

test("RAR repair prompts and sends a separate output path",async({page})=>{
    await page.evaluate(()=>{
        window.__fwWorkspaceMock.handlers.list_directory=({path})=>({path,entries:[
            {name:"example.rar",path:path+"/example.rar",kind:"file",bytes:1234,modified:1}
        ]});
        window.__fwWorkspaceMock.handlers.archive_tool=()=>[];
    });
    await page.locator('#primary-panel [data-action="refresh"]').click();
    await row(page).first().click({button:"right"});
    await btn(page,"Repair RAR").click();
    await expect(dialog(page)).toContainText("recovery record");
    expect(await calls(page,"archive_tool")).toHaveLength(0);
    await btn(dialog(page),"Repair RAR").click();
    await expect(dialog(page)).toHaveCount(0);
    const [{tool,path}]=await calls(page,"archive_tool");
    expect(tool.action).toBe("repairrar");
    expect(tool.destination).toBe(path.replace(".rar",".repaired.rar"));
});

test("private names switch ZIP to encrypted 7Z only on request",async({page})=>{
    await row(page).first().click({button:"right"});
    await btn(page,"Create ZIP or 7Z").click();
    const d=dialog(page);
    const hide=btn(d,"Hide file names with 7Z");
    await expect(hide).toBeHidden();
    await d.locator("input[type=password]").first().fill("fixture");
    await expect(d.locator("select")).toHaveValue("zip");
    await hide.click();
    await expect(d.locator("select")).toHaveValue("7z");
    await expect(d.getByLabel("Destination",{exact:true})).toHaveValue(/[.]7z$/);
    await expect(hide).toBeHidden();
    expect(await calls(page,"native_archive")).toHaveLength(0);
});

test("Escape clears filter and Shift F10 retains a multi-selection",async({page})=>{
    const search=page.locator(primary).getByRole("searchbox");
    await search.fill("photos");
    await expect(row(page)).toHaveCount(1);
    await search.press("Escape");
    await expect(row(page)).toHaveCount(3);
    await row(page).first().click();
    await row(page).nth(1).click({modifiers:["Control"]});
    await row(page).nth(1).press("Shift+F10");
    await expect(dialog(page)).toContainText("2 items");
    await expect(row(page).and(page.locator(".selected"))).toHaveCount(2);
    expect(await calls(page,"execute_file_operation")).toHaveLength(0);
});

test("Alt+Enter shows properties for the focused row without opening it", async ({page}) => {
    await row(page).first().click();
    await row(page).nth(1).press("Alt+Enter");
    expect(await calls(page, "workspace_action")).toEqual([]);
    await expect(dialog(page)).toHaveAccessibleName("Properties");
    await expect(dialog(page)).toContainText("a.txt");
    await btn(dialog(page), "Cancel").click();
    await row(page).first().press("Enter");
    expect((await calls(page, "workspace_action")).at(-1)).toMatchObject({action:"open",path:"C:\\Documents\\b.txt"});
});

test("failed folder navigation restores the address of the visible files", async ({page}) => {
    const panel = page.locator(primary);
    const input = panel.locator(".path-input");
    await page.evaluate(() => {
        window.__fwWorkspaceMock.handlers.list_directory = () => { throw Error("Folder unavailable"); };
    });
    await input.fill("D:\\Unavailable");
    await input.press("Enter");
    await expect(panel.locator(".panel-status")).toContainText("Folder unavailable");
    await expect(input).toHaveValue("C:\\Documents");
    await expect(row(page)).toHaveCount(3);
    await expect(panel.locator('[data-action="back"]')).toBeDisabled();
});

test("workspace counts follow multi-selection, filtering and reopening Files from Home", async ({page}) => {
    const status = page.locator("#workspace-status");
    await row(page).first().click();
    await row(page).nth(1).click({modifiers:["Control"]});
    await expect.soft(status).toHaveText("3 items · 2 selected");
    await page.locator(primary).getByRole("searchbox").fill("txt");
    await expect.soft(status).toHaveText("2 items");
    await page.locator('#navigation [data-page="home"]').click();
    await page.locator('[data-dashboard-page="explorer"]').click();
    await expect(status).toHaveText("2 items");
});

test("sorting keeps the same selected files and filtering clears hidden selections", async ({page}) => {
    const panel = page.locator(primary);
    await row(page).first().click();
    await row(page).last().click({modifiers:["Control"]});
    await btn(panel, "Name").click();
    await expect(panel.locator('.file-row[aria-pressed="true"] .file-name')).toHaveText(["b.txt","photos"]);
    await expect(panel.locator(".panel-status")).toContainText("2 selected");
    await panel.getByRole("searchbox").fill("a.txt");
    await expect(panel.locator(".file-row.selected")).toHaveCount(0);
    await expect(page.locator('[data-file-operation="move"]')).toBeDisabled();
});

test("late cut results cannot overwrite a newer copy", async ({page}) => {
    await page.evaluate(() => {
        window.__fwWorkspaceMock.handlers.capture_source_identity = ({source}) => {
            if (source.endsWith("b.txt")) return new Promise(resolve => { window.finishCut = () => resolve("first"); });
            return "second";
        };
    });
    await row(page).first().click();
    await row(page).first().press("Control+x");
    await row(page).nth(1).click();
    await row(page).nth(1).press("Control+c");
    await expect(page.locator("#operation-message")).toContainText("Ready to paste");
    await page.evaluate(() => window.finishCut());
    await row(page).nth(1).press("Control+v");
    const review = dialog(page);
    await expect(review.locator("strong")).toHaveText("copy", {ignoreCase:true});
    await expect(review.locator("pre")).toHaveText("C:\\Documents\\a.txt");
    expect(await calls(page,"execute_file_operation")).toHaveLength(0);
});

test("editing the transfer folder removes the old destination preview", async ({page}) => {
    await row(page).first().click();
    await row(page).first().press("Control+c");
    await row(page).first().press("Control+v");
    const review = dialog(page);
    const path = review.getByLabel("Destination",{exact:true});
    await path.fill("D:\\Old");
    await btn(review,"Preview changes").click();
    await expect(review.locator("pre")).toContainText("D:\\Old");
    await path.fill("D:\\New");
    await expect(btn(review,"Add to queue")).toBeDisabled();
    await expect(review.locator("pre")).toHaveText("C:\\Documents\\b.txt");
    expect(await calls(page,"execute_file_operation")).toHaveLength(0);
});

test("editing a copy while the source check is pending requires a fresh confirmation", async ({page}) => {
    await page.evaluate(() => {
        window.__fwWorkspaceMock.handlers.capture_source_identity = () =>
            new Promise(resolve => { window.finishCheck = () => resolve("snapshot"); });
    });
    await row(page).first().click();
    await page.locator('[data-file-operation="copy"]').click();
    const target = page.locator("#operation-destination");
    const confirm = page.locator("#operation-confirm");
    await target.fill("D:\\Old\\b.txt");
    await confirm.click();
    await expect(confirm).toBeDisabled();
    await target.fill("D:\\New\\b.txt");
    await page.evaluate(() => window.finishCheck());
    await expect(confirm).toBeEnabled();
    expect(await calls(page,"execute_file_operation")).toHaveLength(0);
    await expect(target).toHaveValue("D:\\New\\b.txt");
    await page.evaluate(() => { window.__fwWorkspaceMock.handlers.capture_source_identity = () => "current"; });
    await confirm.click();
    await expect.poll(async () => (await calls(page,"execute_file_operation")).length).toBe(1);
    expect((await calls(page,"execute_file_operation"))[0].request.destination).toBe("D:\\New\\b.txt");
});
