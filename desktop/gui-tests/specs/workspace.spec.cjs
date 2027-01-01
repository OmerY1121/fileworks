"use strict";

const { test, expect } = require("../fixtures.cjs");
const { installWorkspaceMock } = require("../workspace-mock.cjs");

const source = "C:\\Documents\\data.txt";
const second = "D:\\Backup\\data.txt";
const folder = "D:\\Backup";

const picker = (page, id) =>
    page.locator(`[data-path-picker="${id}"]`);

async function setup(page, selections) {
    await installWorkspaceMock(page, selections);
    await page.goto("/");

    await expect(
        page.locator("#connection")
    ).toHaveText("Core connected");

    await expect(
        page.locator("#primary-panel .file-row")
    ).toHaveCount(1);
}

async function navigate(page, id) {
    await page.locator(
        `#navigation [data-page="${id}"]`
    ).click();

    await expect(
        page.locator(`#${id}-view`)
    ).toBeVisible();
}

async function calls(page, command) {
    return page.evaluate(command =>
        window.__fwWorkspaceMock.calls.filter(
            call => call.command === command
        ),
        command
    );
}

async function chooseFileOperation(page, operation) {
    await page.locator(
        "#primary-panel .file-row"
    ).first().click();

    await page.locator(
        `[data-file-operation="${operation}"]`
    ).click();

    await expect(
        page.locator("#operation-dialog")
    ).toBeVisible();
}

test("hashes a file selected through Browse", async ({ page }) => {
    await setup(page, [source]);
    await navigate(page, "hash");

    await expect(page.locator("#hash-algorithm")).toBeHidden();
    await picker(page, "hash-path").click();

    await expect(
        page.locator("#hash-path")
    ).toHaveValue(source);

    await page.getByRole("button", {
        name: "Calculate",
        exact: true
    }).click();

    await expect(
        page.locator("#hash-result")
    ).toContainText("ab".repeat(32));

    const requests = await calls(page, "calculate_file_hash");

    expect(requests).toHaveLength(1);
    expect(requests[0].args.path).toBe(source);
    expect(requests[0].args.algorithm).toBe("sha256");
});

test("compares two independently selected files", async ({ page }) => {
    await setup(page, [source, second]);
    await navigate(page, "compare");

    await picker(page, "compare-first").click();
    await picker(page, "compare-second").click();

    await expect(
        page.locator("#compare-first")
    ).toHaveValue(source);

    await expect(
        page.locator("#compare-second")
    ).toHaveValue(second);

    await page.getByRole("button", {
        name: "Compare files",
        exact: true
    }).click();

    await expect(
        page.locator("#compare-result")
    ).toContainText("IDENTICAL");

    const requests = await calls(
        page, "compare_file_contents"
    );

    expect(requests[0].args).toEqual({
        first: source,
        second
    });
});

test("selects a directory for duplicate scanning", async ({ page }) => {
    await setup(page, [folder]);
    await navigate(page, "duplicates");

    await picker(page, "duplicates-root").click();

    await expect(
        page.locator("#duplicates-root")
    ).toHaveValue(folder);

    await page.getByRole("button", {
        name: "Scan for duplicates"
    }).click();

    await expect(
        page.locator("#duplicates-result")
    ).toContainText("Scanned files: 2");

    const requests = await calls(page, "scan_duplicates");

    expect(requests[0].args.root).toBe(folder);
    expect(requests[0].args.algorithm).toBe("blake3");
    await expect(page.locator("#duplicates-algorithm")).toBeHidden();

    const selected = await page.evaluate(
        () => window.__fwWorkspaceMock.pickers[0]
    );

    expect(selected.options.directory).toBe(true);
});

test("navigates both Explorer panels independently", async ({ page }) => {
    const primary = "D:\\Work";
    const secondary = "E:\\Backup";

    await setup(page, [primary, secondary]);

    await picker(page, "explorer-primary").click();

    await expect(
        page.locator("#primary-panel .path-input")
    ).toHaveValue(primary);

    await page.locator("#dual-toggle").click();

    await expect(
        page.locator("#secondary-panel")
    ).toBeVisible();

    await picker(page, "explorer-secondary").click();

    await expect(
        page.locator("#secondary-panel .path-input")
    ).toHaveValue(secondary);

    await expect(
        page.locator("#primary-panel .path-input")
    ).toHaveValue(primary);
});

for (const operation of ["copy", "move"]) {
    test(`selects ${operation} destination without starting operation`,
        async ({ page }) => {
            await setup(page, [folder]);

            await chooseFileOperation(page, operation);

            await picker(
                page, "operation-destination"
            ).click();

            await expect(
                page.locator("#operation-destination")
            ).toHaveValue(second);

            await expect(
                page.locator("#operation-dialog")
            ).toBeVisible();

            // A copy can read capacity, but selecting a path never starts an operation.
            if(operation==="copy")await expect(page.locator("#copy-space")).toContainText("Space estimate unavailable");
            const additionalCalls = await page.evaluate(() =>
                window.__fwWorkspaceMock.calls.filter(call =>
                    ![
                        "app_version",
                        "home_directory",
                        "startup_location",
                        "delivery_startup",
                        "signed_update_available",
                        "list_directory",
                        "folder_changed",
                        "list_operation_history",
                        "recycle_supported"
                    ].includes(call.command)
                )
            );

            expect(additionalCalls).toEqual([
                {command:"storage_probe_volume", args:{root:"C:\\", mountId:null}},
                ...(operation==="copy"?[{command:"storage_probe_volume",args:{root:"D:\\",mountId:null}}]:[])
            ]);
        }
    );
}

test("rename accepts a name only and preserves the parent directory", async ({page}) => {
    await setup(page, []);
    await page.evaluate(() => {
        window.__fwWorkspaceMock.handlers = {
            capture_source_identity: () => "fixture",
            execute_file_operation: () => ({completed: true, message:"Operation completed"})
        };
    });
    await chooseFileOperation(page, "rename");
    await expect(picker(page, "operation-destination")).toBeHidden();
    const field = page.locator("#operation-destination");
    await expect(field).toHaveValue("data.txt");
    expect(await field.evaluate(input => input.value.slice(input.selectionStart, input.selectionEnd))).toBe("data");
    await field.fill("..\\bad.txt");
    await page.locator("#operation-confirm").click();
    expect(await calls(page, "capture_source_identity")).toHaveLength(0);
    await field.fill("yeni.txt");
    await page.locator("#operation-confirm").click();
    await expect.poll(async () => (await calls(page, "execute_file_operation")).length).toBe(1);
    expect((await calls(page, "execute_file_operation"))[0].args.request.destination).toBe("C:\\Documents\\yeni.txt");
});

test("selects a backup path without executing overwrite", async ({ page }) => {
    const backup = "D:\\Backup\\data-backup.txt";

    await setup(page, [folder, backup]);

    await chooseFileOperation(page, "copy");

    await picker(page, "operation-destination").click();

    await page.locator(
        "#copy-conflict-policy"
    ).selectOption("overwrite");

    await picker(page, "copy-backup-path").click();

    await expect(
        page.locator("#copy-backup-path")
    ).toHaveValue(backup);

    const selections = await page.evaluate(
        () => window.__fwWorkspaceMock.pickers
    );

    expect(selections[1].command).toBe("save");

    await expect(
        page.locator("#operation-dialog")
    ).toBeVisible();
});

test("browses history by exact file or containing folder without running recovery", async ({ page }) => {
    await setup(page, [source, "D:\\Back", "d:/backup"]);
    await navigate(page, "history");
    await picker(page, "history-file").click();
    await expect(page.locator("#history-search")).toHaveValue(source);
    await expect(page.locator("#history-list .history-item")).toHaveCount(1);
    await picker(page, "history-folder").click();
    await expect(page.locator("#history-status")).toHaveText("0 of 1 records");
    await picker(page, "history-folder").click();
    await expect(page.locator("#history-status")).toHaveText("1 of 1 records");
    await page.locator("#history-search").fill("copy");
    await expect(page.locator("#history-list .history-item")).toHaveCount(1);
    const modes = await page.evaluate(() => window.__fwWorkspaceMock.pickers.map(pick => pick.options.directory));
    expect(modes).toEqual([false, true, true]);
    expect(await calls(page, "run_history_action")).toHaveLength(0);
});

test("selects recovery target without bypassing confirmation", async ({ page }) => {
    const target = "D:\\Backup\\retained.txt";

    await setup(page, [target]);
    await navigate(page, "recovery");
    await page.getByRole("button", { name: "Browse operations" }).click();
    await expect(page.locator("#history-view")).toBeVisible();

    await page.locator(".history-item").first()
        .getByRole("button").click();

    await expect(
        page.locator("#recovery-view")
    ).toBeVisible();

    await page.locator("#recovery-action")
        .selectOption("undo-copy");

    await picker(page, "recovery-target").click();

    await expect(
        page.locator("#recovery-target")
    ).toHaveValue(target);

    await expect(
        page.locator("#recovery-confirm")
    ).not.toBeChecked();

    await expect(
        page.locator("#execute-recovery")
    ).toBeDisabled();

    expect(await calls(page, "run_history_action"))
        .toHaveLength(0);
});

test("preserves paths after picker cancellation and failure", async ({ page }) => {
    await setup(page, [
        null,
        { error: "Dialog unavailable" }
    ]);

    await navigate(page, "hash");

    const input = page.locator("#hash-path");

    await input.fill(source);

    await picker(page, "hash-path").click();

    await expect(input).toHaveValue(source);

    await picker(page, "hash-path").click();

    await expect(
        page.locator("#hash-view .fw-picker-status")
    ).toContainText("Dialog unavailable");

    await expect(input).toHaveValue(source);

    await expect(
        picker(page, "hash-path")
    ).toBeEnabled();
});

test("keeps existing navigation and browser preview functional", async ({ page }) => {
    await page.goto("/");

    await expect(
        page.locator("[data-path-picker]")
    ).toHaveCount(11);

    for (const id of [
        "compare",
        "duplicates",
        "hash",
        "archive-studio",
        "queue",
        "history",
        "recovery",
        "settings",
        "explorer"
    ]) {
        await navigate(page, id);
    }

    await navigate(page, "hash");

    await expect(
        picker(page, "hash-path")
    ).toBeDisabled();
    await navigate(page, "history");
    await expect(picker(page, "history-file")).toBeDisabled();
    await expect(picker(page, "history-folder")).toBeDisabled();

    await expect(
        page.locator("#history-search")
    ).toBeVisible();
});

test("history loads on demand, pages and isolates unresolved records", async ({ page }) => {
    await setup(page, []);
    expect(await calls(page,"list_operation_history")).toHaveLength(0);
    await page.evaluate(() => {
        window.__fwWorkspaceMock.handlers = {
            list_operation_history: () => Array.from({length:121}, (_,i) => ({
                id:"record-" + i, outcome: i === 120 ? "Unresolved" : "Completed",
                kind: "Copy", actions: ["inspect"], source: "test", started_at: 1700000000
            }))
        };
    });
    await navigate(page, "history");
    await expect(page.locator(".history-item")).toHaveCount(50);
    await page.locator("#history-next").click();
    await expect(page.locator("#history-range")).toHaveText("51–100");
    await page.locator("#history-pending").check();
    await expect(page.locator(".history-item")).toHaveCount(1);
    await expect(page.locator(".history-item")).toContainText("record-120");
    expect(await calls(page,"run_history_action")).toHaveLength(0);
});

test("queue pauses before execution, redacts diagnostics and resumes once", async ({page}) => {
    await setup(page,[folder]);
    await page.evaluate(() => {
        window.__fwWorkspaceMock.handlers = {
            capture_source_identity: () => "private-identity",
            execute_file_operation: () => { throw new Error("Access denied: secret-name.txt"); }
        };
    });
    await navigate(page,"queue");
    await page.locator("#pause-queue").click();
    await navigate(page,"explorer");
    await chooseFileOperation(page,"copy");
    await picker(page,"operation-destination").click();
    await page.locator("#operation-confirm").click();
    await navigate(page,"queue");
    await expect(page.locator("#queue-list [data-state=queued]")).toHaveCount(1);
    expect(await calls(page,"execute_file_operation")).toHaveLength(0);
    await page.locator("#pause-queue").click();
    await expect(page.locator("#queue-list [data-state=incomplete]")).toHaveCount(1);
    await expect(page.locator("#review-interruption")).toBeVisible();
    expect(await calls(page,"execute_file_operation")).toHaveLength(1);
    await page.locator("#queue-report").click();
    const report = await page.locator("#queue-summary").inputValue();
    expect(JSON.parse(report).queue.incomplete).toBe(1);
    expect(report).not.toMatch(/private|secret|data\.txt|Backup|Documents|denied/);
    const saved = page.waitForEvent("download");
    await page.locator("#queue-download").click();
    expect((await saved).suggestedFilename()).toBe("Fileonaut-diagnostics.txt");
    await page.reload();
    await page.locator("#review-interruption").click();
    await expect(page.locator("#history-view")).toBeVisible();
    expect(await calls(page,"execute_file_operation")).toHaveLength(0);
    expect(await calls(page,"run_history_action")).toHaveLength(0);
});

test("Turkish explorer keeps the last row and item count inside the window", async ({page}) => {
    await installWorkspaceMock(page);
    await page.addInitScript(() => localStorage.setItem("fileworks.legal.locale", "tr"));
    await page.goto("/");
    await page.evaluate(() => {
        window.__fwWorkspaceMock.handlers = {list_directory: ({path}) => ({
            path, parent:null, skipped:0,
            entries:Array.from({length:28}, (_,i) => ({
                name:"Rapor "+i+".txt", path:path+"\\Rapor "+i+".txt", kind:"file", bytes:12, modified:null
            }))
        })};
    });
    await page.locator('#primary-panel [data-action="refresh"]').click();
    await expect(page.locator("#primary-panel .panel-status")).toHaveText("28 öğe");
    for (const dual of [false,true]) {
        if (dual) await page.locator("#dual-toggle").click();
        for (const [width,height] of [[1280,650],[1024,600],[800,550]]) {
            await page.setViewportSize({width,height});
            for (const panel of await page.locator(".file-panel:visible").all()) {
                await expect(panel.locator(".file-row")).toHaveCount(28);
                const metrics = await panel.evaluate(node => {
                    const list=node.querySelector(".file-list");
                    list.scrollTop=list.scrollHeight;
                    const last=list.lastElementChild.getBoundingClientRect();
                    const status=node.querySelector(".panel-status").getBoundingClientRect();
                    const workspace=node.closest(".workspace");
                    return {visible:last.top>=list.getBoundingClientRect().top && last.bottom<=status.top+1,
                        inside:status.bottom<=innerHeight, extra:workspace.scrollHeight-workspace.clientHeight,
                        width:workspace.scrollWidth-workspace.clientWidth};
                });
                expect(metrics, width+"px dual="+dual).toEqual({visible:true,inside:true,extra:0,width:0});
            }
        }
    }
    await page.locator("#primary-panel .file-row").last().click();
    await expect(page.locator("#primary-panel .panel-status")).toContainText("28 öğe · 1 seçili");
});

test("ZIP shortcut prepares multiple sources and preserves both", async ({page}) => {
    await setup(page);
    await page.evaluate(() => {
        window.__fwWorkspaceMock.handlers = {list_directory: ({path}) => ({
            path, parent:null, skipped:0,
            entries:["a.jpg","b.mp4","Archive.zip"].map(name => ({
                name, path:path+"\\"+name, kind:"file", bytes:12, modified:null
            }))
        })};
    });
    const panel = page.locator("#primary-panel");
    await panel.locator('[data-action="refresh"]').click();
    await panel.locator(".file-row").first().click();
    await panel.locator(".file-row").nth(1).click({modifiers:["Control"]});
    await expect(panel.locator(".file-row.selected")).toHaveCount(2);
    await expect(page.locator('[data-file-operation="rename"]')).toBeEnabled();
    await panel.getByRole("button", {name:"ZIP",exact:true}).click();
    await expect(page.locator('[data-archive-handoff="sources"]')).toHaveValue(/a.jpg\n.*b.mp4/);
    await expect(page.locator('[data-archive-handoff="destination"]')).toHaveValue(/Archive \(2\).zip$/);
    await expect(page.locator(".fw-archive-form select").last()).toHaveValue("store");
});

test("folder star persists and the advanced group can be folded", async ({page}) => {
    await setup(page);
    const star = page.locator("#primary-panel").getByRole("button",{name:"Favorite folder"});
    await star.click();
    await page.locator("button.nav-group-heading").click();
    await page.reload();
    await expect(star).toHaveAttribute("aria-pressed","true");
    await expect(star.locator("use")).toHaveAttribute("href","#fw-icon-star");
    await expect(page.locator('.nav-button[data-page="fileflow"]')).toBeHidden();
    await page.locator("button.nav-group-heading").click();
    await expect(page.locator('.nav-button[data-page="fileflow"]')).toBeVisible();
});

test("dropping a ZIP prepares extraction without writing", async ({page}) => {
    await installWorkspaceMock(page);
    await page.addInitScript(() => {
        window.__TAURI__.webview = { getCurrentWebview: () => ({
            async onDragDropEvent(listener) { window.simulateDrop = listener; }
        }) };
    });
    await page.goto("/");
    await page.evaluate(() => window.simulateDrop({payload:{
        type:"drop", paths:["C:\\Photos\\Holiday.zip"]
    }}));
    await expect(page.locator('[data-archive-handoff="destination"]')).toHaveValue("C:\\Photos\\Holiday");
    expect(await page.evaluate(() => window.__fwWorkspaceMock.calls.filter(
        call => call.command.includes("archive_studio_run")
    ))).toEqual([]);
});

test("Delete requires a selected file and confirmation, never Shift+Delete", async ({page}) => {
    await installWorkspaceMock(page, [], {recycle:true});
    await page.goto("/");
    const row = page.locator("#primary-panel .file-row").first();
    const dialog = page.locator("#trash-dialog");
    const calls = () => page.evaluate(() => window.__fwWorkspaceMock.calls
        .filter(call => call.command === "recycle_file").map(call => call.args.source));
    await expect(page.locator("#trash-button")).toBeDisabled();
    await row.click();
    await row.press("Shift+Delete");
    await expect(dialog).toBeHidden();
    await row.press("Delete");
    await expect(page.locator("#trash-source")).toHaveText(source);
    await expect(page.locator("#trash-cancel")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    expect(await calls()).toEqual([]);
    await page.evaluate(() => {
        window.__fwWorkspaceMock.handlers = {recycle_file: () => "Recycled"};
    });
    await row.press("Delete");
    await dialog.locator('[type="submit"]').click();
    await expect(page.locator("#operation-message")).toHaveText("Recycled");
    expect(await calls()).toEqual([source]);
});

test("trash rejects folders and links and confirms the complete file group", async ({page}) => {
    await installWorkspaceMock(page, [], {recycle:true});
    await page.goto("/");
    await page.evaluate(() => {
        window.__fwWorkspaceMock.handlers = {list_directory: ({path}) => ({
            path, parent:null, skipped:0,
            entries:["directory","link","file","file"].map((kind,index) => ({
                name:"sample"+index, path:path+"\\sample"+index, kind, bytes:10, modified:null
            }))
        })};
    });
    const panel = page.locator("#primary-panel");
    await panel.locator('[data-action="refresh"]').click();
    const rows = panel.locator(".file-row");
    await expect(rows).toHaveCount(4);
    const trash = page.locator("#trash-button");
    for (const index of [0,1]) {
        await rows.nth(index).click();
        await expect(trash).toBeDisabled();
    }
    await rows.nth(2).click();
    await expect(trash).toBeEnabled();
    await rows.nth(3).click({modifiers:["Control"]});
    await expect(trash).toBeEnabled();
    await trash.click();
    await expect(page.locator("#trash-source")).toContainText("sample2");
    await expect(page.locator("#trash-source")).toContainText("sample3");
    await page.locator("#trash-cancel").click();
    expect(await page.evaluate(() => window.__fwWorkspaceMock.calls.some(c => c.command==="recycle_file"))).toBe(false);
});

for(const kind of ["file","directory"]){
test("cross-drive "+kind+" move requires a second approval after copy", async ({page}) => {
    await installWorkspaceMock(page,[],{recycle:true});
    await page.goto("/");
    await page.evaluate((kind)=>{
        window.__fwWorkspaceMock.handlers={
            list_directory:({path})=>({path,parent:null,skipped:0,entries:[
                {name:"photos",path:path+"\\photos",kind,bytes:null,modified:null}
            ]}),
            capture_source_identity:()=>"original",
            execute_file_operation:()=>({completed:true,message:"ok"}),
            recycle_folder:()=>null
        };
    },kind);
    await page.locator('#primary-panel [data-action="refresh"]').click();
    await page.locator("#primary-panel .file-row").first().click();
    await page.locator('[data-file-operation="move"]').click();
    await page.locator("#operation-destination").fill("D:\\photos");
    await page.locator("#operation-confirm").click();
    const d=page.getByRole("dialog",{name:kind==="file"?"Finish file move":"Finish folder move"});
    await expect(d).toBeVisible();
    const ops=()=>page.evaluate(()=>window.__fwWorkspaceMock.calls.filter(c=>
        ["execute_file_operation","recycle_folder"].includes(c.command)));
    const requests=await ops();
    expect(requests).toHaveLength(1);
    expect(requests[0].args.request.action).toBe("copy");
    await d.getByRole("button",{name:"Cancel"}).click();
    expect(await ops()).toHaveLength(1);
});
}

test("paused replacement resumes with the approved backup path",async({page})=>{
    const backup="D:\\Backup\\old.txt";
    await setup(page,[folder,backup]);
    await page.evaluate(()=>{
        let stop;
        window.__fwWorkspaceMock.handlers={
            capture_source_identity:()=>"source-id",
            execute_file_operation:()=>stop?{completed:true,message:"ok"}:
                new Promise((resolve,reject)=>{stop=()=>reject("Transfer paused");}),
            cancel_file_operation:()=>{stop();return true;}
        };
    });
    await chooseFileOperation(page,"copy");
    await picker(page,"operation-destination").click();
    await page.locator("#copy-conflict-policy").selectOption("overwrite");
    await picker(page,"copy-backup-path").click();
    await page.locator("#operation-confirm").click();
    await navigate(page,"queue");
    await page.getByRole("button",{name:"Pause transfer",exact:true}).click();
    await page.getByRole("button",{name:"Resume transfer",exact:true}).click();
    await expect(page.locator("#queue-list [data-state=completed]")).toHaveCount(1);
    const requests=await calls(page,"execute_file_operation");
    expect(requests).toHaveLength(2);
    expect(requests[0].args.request).toMatchObject({backup,policy:"overwrite",resumable:true});
    expect(requests[1].args.request).toEqual(requests[0].args.request);
});

test("external ZIP drop uses the panel under the pointer without writing", async ({page})=>{
    await installWorkspaceMock(page,["E:\\Backup"]);
    await page.addInitScript(()=>{
        window.__TAURI__.webview={getCurrentWebview:()=>({
            async onDragDropEvent(listener){window.simulateDrop=listener;}
        })};
    });
    await page.goto("/");
    await page.locator("#dual-toggle").click();
    await picker(page,"explorer-secondary").click();
    await expect(page.locator("#secondary-panel .path-input")).toHaveValue("E:\\Backup");
    await page.locator("#primary-panel .file-row").first().click();
    await page.locator("#secondary-panel").evaluate(panel=>{
        const r=panel.getBoundingClientRect();
        const position={x:(r.left+r.width/2)*devicePixelRatio,y:(r.top+r.height/2)*devicePixelRatio};
        window.simulateDrop({payload:{type:"drop",paths:["C:\\Photos\\Holiday.zip"],position}});
    });
    await expect(page.locator('[data-archive-handoff="destination"]')).toHaveValue("E:\\Backup\\Holiday");
    expect(await calls(page,"archive_studio_run")).toHaveLength(0);
});
