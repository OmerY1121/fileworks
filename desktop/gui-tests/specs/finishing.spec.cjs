"use strict";
const {test,expect}=require("../fixtures.cjs");
const {installWorkspaceMock}=require("../workspace-mock.cjs");
async function start(page){
    await installWorkspaceMock(page,[],{recycle:true});
    await page.addInitScript(()=>{
        const kb=1024;
        const file=(path,name,bytes)=>({kind:bytes===null?"directory":"file",path:path+"\\"+name,name,bytes,modified:null});
        window.__fwWorkspaceMock.handlers={
            list_directory:({path})=>({path,parent:null,skipped:0,entries:path.startsWith("C:")?
                [file(path,"demo.txt",kb),file(path,"second.txt",2*kb),file(path,"folder",null)]:[]}),
            storage_probe_volume:({root})=>({space:{totalBytes:"102400",freeBytes:"5120",usedBytes:"97280",
                usedPercent:95,availableBytes:root.startsWith("E")?"256":"4096"}}),
            workspace_action:({action})=>action==="size"?"3072":"file",
            capture_source_identity:()=>"id"
        };
    });
    await page.goto("/");
    await expect(page.locator("#primary-panel .file-row")).toHaveCount(3);
}
const row=(page,i)=>page.locator("#primary-panel .file-row").nth(i);
async function drag(page,i,button){
    const from=await row(page,i).boundingBox();
    const to=await page.locator(button).boundingBox();
    await page.mouse.move(from.x+40,from.y+from.height/2);
    await page.mouse.down();
    await page.mouse.move(to.x+to.width/2,to.y+to.height/2,{steps:5});
    await expect(page.locator(button)).toHaveClass(/dock-target/);
    await page.mouse.up();
    await expect(page.locator(".dock-target")).toHaveCount(0);
}
test("meter shows capacity and low-space notice on focus and hover",async({page})=>{
    await start(page);
    const meter=page.locator("#primary-panel .drive-space");
    await expect(meter).toHaveAttribute("data-usage","critical");
    await meter.hover();
    const tip=page.locator(".drive-detail:visible");
    for(const text of ["Low disk space","100.0 KiB","95.0 KiB","5.0 KiB","4.0 KiB"])await expect(tip).toContainText(text);
    await page.mouse.move(0,0);
    await expect(tip).toHaveCount(0);
    await meter.focus();
    await expect(tip).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(tip).toHaveCount(0);
});
test("Dock preferences persist, disable motion and reset",async({page})=>{
    await start(page);
    const settings=page.locator('[data-page="settings"]').first();
    await settings.click();
    for(const [id,value] of [["strength","35"],["speed","130"]]){
        await page.locator("#dock-"+id).fill(value);
    }
    await page.locator("#dock-enabled").uncheck();
    await page.reload();
    await row(page,0).click();
    await page.locator('[data-file-operation="copy"]').hover();
    await expect(page.locator('.actions [data-icon="copy"]')).toHaveCSS("transform","none");
    await settings.click();
    await expect(page.locator("#dock-strength")).toHaveValue("35");
    await expect(page.locator("#dock-speed")).toHaveValue("130");
    await page.locator("#dock-defaults").click();
    await expect(page.locator("#dock-enabled")).toBeChecked();
    await expect(page.locator("#dock-strength")).toHaveValue("65");
    await expect(page.locator("#dock-speed")).toHaveValue("100");
    await page.emulateMedia({reducedMotion:"reduce"});
    await expect(page.locator("#dock-reduced")).toBeVisible();
    await expect(page.locator("#dock-speed")).toBeDisabled();
});
test("Dock drops stage the dragged item for each action without performing file operations",async({page})=>{
    await start(page);
    for(const op of ["copy","move","rename"]){
        await row(page,1).click();
        await drag(page,0,'[data-file-operation="'+op+'"]');
        await expect(page.locator("#operation-dialog")).toBeVisible();
        await expect(page.locator("#operation-source")).toHaveValue("C:\\Documents\\demo.txt");
        await page.locator("#operation-cancel").click();
    }
    await drag(page,1,"#trash-button");
    await expect(page.locator("#trash-source")).toHaveText("C:\\Documents\\second.txt");
    await page.locator("#trash-cancel").click();
    await drag(page,2,"#analyze-current-directory");
    await expect(page.locator("#fw-storage-directory-path")).toHaveValue("C:\\Documents\\folder");
    expect(await page.evaluate(()=>window.__fwWorkspaceMock.calls.filter(c=>
        ["execute_file_operation","recycle_file","storage_scan_directory"].includes(c.command)))).toEqual([]);
});
test("copy estimates respect quotas, ignore stale replies and scan folders on demand",async({page})=>{
    await start(page);
    await row(page,0).click();
    const copy=page.locator('[data-file-operation="copy"]');
    await copy.click();
    const target=page.locator("#operation-destination");
    const out=page.locator("#copy-space");
    await target.fill("D:\\dest\\demo.txt");
    await expect(out).toContainText("3.0 KiB");
    await page.evaluate(()=>{
        const h=window.__fwWorkspaceMock.handlers;
        const probe=h.storage_probe_volume;
        h.storage_probe_volume=args=>args.root.startsWith("F")?new Promise(r=>{window.finishProbe=()=>r(probe(args));}):probe(args);
    });
    await target.fill("F:\\dest\\demo.txt");
    await page.waitForFunction(()=>!!window.finishProbe);
    await target.fill("E:\\dest\\demo.txt");
    await page.evaluate(()=>window.finishProbe());
    await expect(out).toHaveText("E: · Additional space needed · 768 B");
    await page.locator("#operation-cancel").click();
    await row(page,2).click();
    await copy.click();
    await target.fill("D:\\dest\\folder");
    await page.getByText("Calculate including folders",{exact:true}).click();
    await expect(out).toContainText("1.0 KiB");
});
test("group drop previews only planned copies, invalidates the estimate when edited",async({page})=>{
    await start(page);
    await row(page,0).click();
    await row(page,1).click({modifiers:["Control"]});
    await drag(page,1,'[data-file-operation="copy"]');
    const d=page.locator(".workspace-dialog[open]");
    const destination=d.getByLabel("Destination",{exact:true});
    await destination.fill("D:\\Backup");
    await d.getByText("Preview changes",{exact:true}).click();
    await expect(d.locator(".copy-space")).toContainText("1.0 KiB");
    await destination.fill("E:\\Backup");
    await expect(d.locator(".copy-space")).toBeHidden();
    await expect(d.getByText("Add to queue",{exact:true})).toBeDisabled();
});

test("native Dock drops never recycle unrelated external files or extract a dropped archive",async({page})=>{
    await start(page);
    await row(page,0).click();
    await page.evaluate(async()=>{
        const panel=explorerPanels.primary;
        await fwWorkspace.nativeDockDrop(["D:\\outside.txt"],panel,document.getElementById("trash-button"));
    });
    await expect(page.locator("#trash-dialog")).not.toBeVisible();
    await expect(page.locator("#operation-message")).toContainText("Open these items");
    await page.evaluate(async()=>{
        await fwWorkspace.nativeDockDrop(["D:\\outside.zip"],explorerPanels.primary,document.querySelector('[data-file-operation="copy"]'));
    });
    await expect(page.locator(".workspace-dialog[open]")).toContainText("outside.zip");
    expect(await page.evaluate(()=>window.__fwWorkspaceMock.calls.filter(c=>
        ["recycle_file","execute_file_operation","extract_archive"].includes(c.command)))).toEqual([]);
});
