"use strict";

const { test, expect } = require("../fixtures.cjs");
const { installWorkspaceMock } = require("../workspace-mock.cjs");

async function open(page) {
    await installWorkspaceMock(page);
    await page.goto("/");
    await page.evaluate(() => {
        const core = window.__TAURI__.core;
        const original = core.invoke;
        const definitions = new Map();
        const calls = [];
        let rejectPreview;
        window.fileflowMock = { calls, hold: false, copyReview: false };
        core.invoke = async (command, args) => {
            if (!command.startsWith("fileflow_")) return original(command, args);
            calls.push({ command, args });
            if (command === "fileflow_validate_definition") {
                if (args.document.includes('"unexpected":')) throw new Error("Invalid FileFlow document.");
            } else if (command === "fileflow_save_definition") {
                if (definitions.has(args.id)) throw new Error("Record already exists");
                definitions.set(args.id, args.document);
            } else if (command === "fileflow_load_definition") {
                return definitions.get(args.id);
            } else if (command === "fileflow_preview") {
                if (window.fileflowMock.hold) {
                    return new Promise((resolve, reject) => { rejectPreview = reject; });
                }
                return { skipped: false, validation_required: window.fileflowMock.validation, action_review: window.fileflowMock.actionReview, copy_review: window.fileflowMock.copyReview, steps: JSON.parse(args.document).workflow.actions.map(action => ({
                    review: action.kind === "hash" ? "read_only" : "new_output",
                    destination_payload_bytes: action.kind === "hash" ? 0 : 4,
                    detail: action.kind === "hash" ? "BLAKE3 sample" : null
                })) };
            } else if (command === "fileflow_cancel_preview") {
                rejectPreview(new Error("FileFlow preview cancelled"));
                return true;
            } else if (command === "fileflow_queue_copy" || command === "fileflow_discard_queued") {
                return;
            } else if (command === "fileflow_confirm_action") {
                return "ZIP created. Operation mock";
            } else if (command === "fileflow_confirm_copy") {
                return "Copy completed. Operation ID: mock-copy";
            } else if (command === "fileflow_monitor") {
                return [{ source: "incoming/report.csv", outcome: "1 step previewed." }];
            } else {
                throw new Error(`Unexpected FileFlow command ${command}`);
            }
        };
    });
    await page.getByRole("button", { name: "FileFlow Automation", exact: true }).click();
    return page.getByRole("region", { name: "FileFlow Automation" });
}

async function addAction(view, kind) {
    await view.getByLabel("Action type").selectOption(kind);
    await view.getByRole("button", { name: "Add action" }).click();
}

test("builds typed blocks and sends reordered actions to a read-only preview", async ({ page }) => {
    const view = await open(page);
    await view.getByLabel("Trigger", { exact: true }).selectOption("file_created");
    await view.getByLabel("Watch folder").fill("incoming");
    await view.getByLabel("Condition type").selectOption("extension");
    await view.getByRole("button", { name: "Add condition" }).click();
    await view.getByLabel("Extension without dot").fill("csv");
    await addAction(view, "copy");
    await view.getByLabel("Relative destination", { exact: true }).fill("backup/report.csv");
    await addAction(view, "hash");
    await view.getByRole("listitem", { name: "Hash block 2" }).locator("[draggable]").dragTo(
        view.getByRole("listitem", { name: "Copy block 1" })
    );
    await expect(view.getByRole("listitem", { name: "Hash block 1" })).toBeVisible();
    await view.getByRole("listitem", { name: "Hash block 1" }).getByRole("button", { name: "Move down" }).click();
    await expect(view.getByRole("listitem", { name: "Hash block 2" })).toBeVisible();
    await view.getByLabel("Preview input relative to the source folder").fill("incoming/report.csv");
    await view.getByRole("button", { name: "Preview workflow" }).click();
    await expect(view.getByRole("status")).toHaveText("Preview ready for review. No files changed.");
    await expect(view.locator("#fileflow-review")).toContainText("BLAKE3 sample");
    const calls = await page.evaluate(() => window.fileflowMock.calls);
    expect(calls.map(call => call.command)).toEqual(["fileflow_preview"]);
    expect(JSON.parse(calls[0].args.document)).toEqual({
        version: 1,
        workflow: {
            name: "Untitled workflow",
            trigger: { kind: "file_created", folder: "incoming" },
            conditions: [{ kind: "extension", value: "csv" }],
            actions: [{ kind: "copy", destination: "backup/report.csv" }, { kind: "hash" }]
        }
    });
});

test("imports inert text, saves and restores a template, and rejects invalid imports", async ({ page }) => {
    const view = await open(page);
    const uploaded = { version: 1, workflow: {
        name: "<img src=x onerror=alert(1)>", trigger: { kind: "manual" }, conditions: [], actions: [{ kind: "hash" }]
    } };
    const picker = view.getByLabel("Import workflow JSON");
    const importJson = async value => picker.setInputFiles({
        name: "workflow.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(value))
    });
    await importJson(uploaded);
    await expect(view.getByLabel("Workflow name")).toHaveValue(uploaded.workflow.name);
    await expect(view.locator("img")).toHaveCount(0);
    const downloadEvent = page.waitForEvent("download");
    await view.getByRole("button", { name: "Export JSON" }).click();
    expect((await downloadEvent).suggestedFilename()).toBe("fileflow-workflow.json");
    await view.getByLabel("Record ID").fill("reports");
    await view.getByLabel("Store as a template").check();
    await view.getByRole("button", { name: "Save new record" }).click();
    await expect(view.getByRole("status")).toHaveText("Saved a new local record.");
    await view.getByLabel("Workflow name").fill("Changed");
    await view.getByRole("button", { name: "Load record" }).click();
    await expect(view.getByLabel("Workflow name")).toHaveValue(uploaded.workflow.name);
    await importJson({ ...uploaded, version: 2 });
    await expect(view.getByRole("status")).toHaveText("Unsupported FileFlow document version.");
    await expect(view.getByLabel("Workflow name")).toHaveValue(uploaded.workflow.name);
    const calls = await page.evaluate(() => window.fileflowMock.calls);
    expect(calls.map(call => call.command)).toEqual([
        "fileflow_validate_definition", "fileflow_save_definition", "fileflow_load_definition"
    ]);
    expect(calls.slice(1).map(call => call.args.template)).toEqual([true, true]);
});

test("cancels the active preview and leaves the review empty", async ({ page }) => {
    const view = await open(page);
    await page.evaluate(() => { window.fileflowMock.hold = true; });
    await addAction(view, "hash");
    await view.getByLabel("Preview input relative to the source folder").fill("report.csv");
    await view.getByRole("button", { name: "Preview workflow" }).click();
    await view.getByRole("button", { name: "Cancel preview" }).click();
    await expect(view.getByRole("status")).toHaveText("Preview cancelled.");
    await expect(view.locator("#fileflow-review li")).toHaveCount(0);
    const calls = await page.evaluate(() => window.fileflowMock.calls);
    expect(calls.map(call => call.command)).toEqual(["fileflow_preview", "fileflow_cancel_preview"]);
    expect(calls[1].args.id).toBe(calls[0].args.id);
});

test("folder trigger can wait for a read-only preview without a manual source path", async ({ page }) => {
    const view = await open(page);
    await expect(view.getByRole("button", { name: "Wait for trigger" })).toBeHidden();
    await view.getByLabel("Trigger", { exact: true }).selectOption("file_created");
    await view.getByLabel("Watch folder").fill("incoming");
    await addAction(view, "hash");
    await view.getByRole("button", { name: "Wait for trigger" }).click();
    await expect(view.getByRole("status")).toHaveText("Preview ready for review. No files changed.");
    const calls = await page.evaluate(() => window.fileflowMock.calls);
    expect(calls).toHaveLength(1);
    expect(calls[0]).toMatchObject({ command: "fileflow_preview", args: { source: "", waitForTrigger: true } });
});

test("only a separate copy review action asks the desktop to confirm the copy", async ({ page }) => {
    const view = await open(page);
    await page.evaluate(() => { window.fileflowMock.copyReview = true; });
    await addAction(view, "copy");
    await view.getByLabel("Relative destination", { exact: true }).fill("backup.csv");
    await view.getByLabel("Preview input relative to the source folder").fill("report.csv");
    await view.getByRole("button", { name: "Preview workflow" }).click();
    const review = view.getByRole("button", { name: "Review and copy" });
    await expect(review).toBeVisible();
    expect(await page.evaluate(() => window.fileflowMock.calls.map(call => call.command))).toEqual(["fileflow_preview"]);
    await review.click();
    await expect(view.getByRole("status")).toHaveText("Copy completed. Operation ID: mock-copy");
    const calls = await page.evaluate(() => window.fileflowMock.calls);
    expect(calls[1]).toEqual({ command: "fileflow_confirm_copy", args: { id: calls[0].args.id } });
    await expect(review).toBeHidden();
});

test("monitor shows discovered events without presenting copy approval controls", async ({ page }) => {
    const view = await open(page);
    const monitor = view.getByRole("button", { name: "Monitor triggers" });
    await expect(monitor).toBeHidden();
    await view.getByLabel("Trigger", { exact: true }).selectOption("file_created");
    await view.getByLabel("Watch folder").fill("incoming");
    await addAction(view, "hash");
    await monitor.click();
    await expect(view.getByRole("status")).toHaveText("Monitoring ended. 1 trigger previews recorded.");
    await expect(view.locator("#fileflow-review")).toContainText("incoming/report.csv");
    await expect(view.getByRole("button", { name: "Review and copy" })).toBeHidden();
    expect(await page.evaluate(() => window.fileflowMock.calls.map(call => call.command))).toEqual(["fileflow_monitor"]);
});

test("continuous monitoring is opt-in and queued copies retain their preview IDs", async ({ page }) => {
    const view = await open(page);
    await page.evaluate(() => { window.fileflowMock.copyReview = true; });
    await addAction(view, "copy");
    await view.getByLabel("Relative destination", { exact: true }).fill("backup.csv");
    await view.getByLabel("Preview input relative to the source folder").fill("report.csv");
    await view.getByRole("button", { name: "Preview workflow" }).click();
    await view.getByRole("button", { name: "Queue copy for approval" }).click();
    await view.getByLabel("Trigger", { exact: true }).selectOption("file_created");
    await view.getByLabel("Watch folder").fill("incoming");
    await view.getByLabel("Monitor until stopped").check();
    await view.getByRole("button", { name: "Monitor triggers" }).click();
    await view.getByRole("button", { name: "Review queued copy" }).click();
    await expect(view.getByRole("status")).toContainText("Copy completed");
    const calls = await page.evaluate(() => window.fileflowMock.calls);
    expect(calls.map(call => call.command)).toEqual(["fileflow_preview", "fileflow_queue_copy", "fileflow_monitor", "fileflow_confirm_copy"]);
    expect(calls[2].args.continuous).toBe(true);
    expect(calls[3].args.id).toEqual(calls[0].args.id);
});

test("a reviewed ZIP requires a separate action confirmation", async ({ page }) => {
    const view=await open(page);
    await page.evaluate(()=>{window.fileflowMock.actionReview="Create ZIP";});
    await addAction(view,"zip");
    await view.getByLabel("Relative .zip destination",{exact:true}).fill("out.zip");
    await view.getByLabel("Preview input relative to the source folder").fill("report.csv");
    await view.getByRole("button",{name:"Preview workflow"}).click();
    const run=view.getByRole("button",{name:"Review and run action"});
    await expect(run).toBeVisible();
    await run.click();
    await expect(view.getByRole("status")).toHaveText("ZIP created. Operation mock");
    const calls=await page.evaluate(()=>window.fileflowMock.calls);
    expect(calls.map(call=>call.command)).toEqual(["fileflow_preview","fileflow_confirm_action"]);
    expect(calls[1].args.id).toBe(calls[0].args.id);
});


test("arming a monitor sends the selected input and explicit trigger approval request", async ({page}) => {
    const view=await open(page);
    await view.getByLabel("Trigger",{exact:true}).selectOption("interval");
    await addAction(view,"zip");
    await view.getByLabel("Relative .zip destination").fill("report.zip");
    await view.getByLabel("Preview input relative to the source folder").fill("report.csv");
    const arm=view.getByLabel(/Preapprove this input once/);
    await expect(arm).not.toBeChecked();
    await arm.check();
    await view.getByRole("button",{name:"Monitor triggers"}).click();
    await expect(view.getByRole("status")).toContainText("recent results");
    const calls=await page.evaluate(()=>window.fileflowMock.calls);
    expect(calls[0].args).toMatchObject({source:"report.csv",runReviewed:true});
});

test("Windows preview-only actions explain why approval is unavailable",async({page})=>{
    const view=await open(page);
    await page.evaluate(()=>{window.fileflowMock.validation=true;});
    await addAction(view,"zip");
    await view.getByLabel("Relative .zip destination",{exact:true}).fill("out.zip");
    await view.getByLabel("Preview input relative to the source folder").fill("report.csv");
    await view.getByRole("button",{name:"Preview workflow"}).click();
    await expect(view.getByRole("status")).toContainText("Windows validation build");
    await expect(view.getByRole("button",{name:"Review and run action"})).toBeHidden();
});
