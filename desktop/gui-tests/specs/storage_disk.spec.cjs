"use strict";
const { test, expect } = require("../fixtures.cjs");

async function openDisk(page, options = {}) {
    await page.addInitScript(options => {
        const mock = { calls: [], scanResolve: null, scanReject: null };
        window.__diskMock = mock;
        window.__TAURI__ = { dialog: { open: async () => "C:\\Data" }, core: {
            async invoke(command, args = {}) {
                mock.calls.push({ command, args });
                switch (command) {
                    case "app_version": return "0.8.0";
                    case "home_directory": return "C:\\Data";
                    case "startup_location": return null;
                    case "list_directory": return { path: args.path, parent: null, entries: [], skipped: 0 };
                    case "recycle_supported": return false;
                    case "list_operation_history": return [];
                    case "storage_volume_page": return { total: 2, offset: 0, volumes: [
                        { root: "C:\\", displayRoot: "C:\\", kind: "Fixed", filesystem: "NTFS", mountId: null, probeSupported: true },
                        { root: "N:\\", displayRoot: "N:\\", kind: "Network", probeSupported: false }
                    ] };
                    case "storage_probe_volume": return { volume: { displayRoot: args.root }, label: "System", space: { totalBytes: "1073741824", freeBytes: "536870912", availableBytes: "268435456", usedBytes: "536870912", usedPercent: 50, scope: "CallerMayBeQuotaLimited" } };
                    case "storage_scan_directory": {
                        if (options.pending) return new Promise((resolve, reject) => { mock.scanResolve = resolve; mock.scanReject = reject; });
                        return { jobId: args.jobId, root: args.root, complete: !options.partial, completion: options.partial ? "EntryLimitReached" : "Finished", logicalBytes: "4096", fileCount: 51, directoryCount: 2, emptyDirectoryCount: 0 };
                    }
                    case "storage_scope_summary": return { displayPath: args.scope === null ? "C:\\Data" : "C:\\Data\\Child", parentIndex: args.scope === null ? null : 0, logicalBytes: "4096", fileCount: "51", directFileCount: args.scope === null ? "51" : "0", childDirectoryCount: args.scope === null ? 1 : 0, complete: !options.partial };
                    case "storage_scope_page": return args.directories ? (args.scope === null ? [{ directoryIndex: 1, name: "Child", displayPath: "C:\\Data\\Child", logicalBytes: "1024" }] : []) : Array.from({ length: args.offset === 0 ? 50 : 1 }, (_, i) => ({ fileIndex: args.offset + i, name: `file-${args.offset + i}.txt`, displayPath: `C:\\Data\\file-${args.offset + i}.txt`, logicalBytes: "64" }));
                    case "storage_cancel_scan": return true;
                    case "storage_clear_scan": return true;
                    default: return null;
                }
            }
        } };
    }, options);
    await page.goto("/");
    await page.getByRole("button", { name: "Disk tools", exact: true }).click();
    await page.getByRole("button", { name: "File and folder sizes", exact: true }).click();
    const view = page.locator("#storage-studio-view");
    await expect(view.getByText("1–2 of 2 volumes")).toBeVisible();
    return view;
}
async function start(view) {
    await view.getByRole("button", { name: "Browse directory" }).click();
    await expect(view.getByLabel("Directory path")).toHaveValue("C:\\Data");
    await view.getByRole("button", { name: "Start scan" }).click();
}

test("volume capacity distinguishes used, free, and quota-limited available bytes", async ({ page }) => {
    const view = await openDisk(page);
    await expect(view.getByRole("button", { name: "Capacity", exact: true })).toHaveCount(1);
    await view.getByRole("button", { name: "Capacity", exact: true }).click();
    await expect(view.getByText("1.0 GiB", { exact: true })).toBeVisible();
    await expect(view.getByText("256.0 MiB", { exact: true })).toBeVisible();
    await expect(view.getByText("Capacity may be limited by the caller's quota.")).toBeVisible();
    const args = await page.evaluate(() => window.__diskMock.calls.find(call => call.command === "storage_probe_volume").args);
    expect(args).toEqual({ root: "C:\\", mountId: null });
});
test("scan uses real IPC shape and navigates indexed child folders and file pages", async ({ page }) => {
    const view = await openDisk(page);
    await start(view);
    await expect(view.getByText("Scan completed.")).toBeVisible();
    await view.getByRole("button", { name: "Child", exact: true }).click();
    await expect(view.getByText("C:\\Data\\Child", { exact: true })).toBeVisible();
    await view.getByRole("button", { name: "Scan root" }).click();
    await view.getByRole("button", { name: "Files", exact: true }).click();
    await expect(view.getByText("1–50 of 51 files")).toBeVisible();
    await view.getByRole("button", { name: "Next page", exact: true }).click();
    await expect(view.getByText("51–51 of 51 files")).toBeVisible();
    await expect(view.getByText("file-50.txt", { exact: true })).toBeVisible();
    const calls = await page.evaluate(() => window.__diskMock.calls.filter(call => call.command === "storage_scope_page"));
    expect(calls.some(call => call.args.scope === 1)).toBe(true);
    expect(calls.at(-1).args).toMatchObject({ scope: null, directories: false, offset: 50, limit: 50 });
});
test("incomplete report survives panel navigation and clear removes the snapshot", async ({ page }) => {
    const view = await openDisk(page, { partial: true });
    await start(view);
    await expect(view.getByText(/Results are partial/)).toBeVisible();
    await view.getByRole("button", { name: "Back to overview" }).click();
    await view.getByRole("button", { name: "File and folder sizes", exact: true }).click();
    await expect(view.getByText(/Results are partial/)).toBeVisible();
    await view.getByRole("button", { name: "Clear scan" }).click();
    await expect(view.getByText("Scan cleared.")).toBeVisible();
    await expect(view.getByRole("heading", { name: "Scan contents" })).toBeHidden();
    const count = await page.evaluate(() => window.__diskMock.calls.filter(call => call.command === "storage_scan_directory").length);
    expect(count).toBe(1);
});
test("cancellation disables new scans until the worker returns", async ({ page }) => {
    const view = await openDisk(page, { pending: true });
    await start(view);
    await expect(view.getByRole("button", { name: "Start scan" })).toBeDisabled();
    await view.getByRole("button", { name: "Cancel scan" }).click();
    await expect(view.getByText(/waiting for scan to stop/)).toBeVisible();
    await expect(view.getByRole("button", { name: "Start scan" })).toBeDisabled();
    await page.evaluate(() => window.__diskMock.scanReject("Storage scan cancelled"));
    await expect(view.getByText("Storage scan cancelled", { exact: true })).toBeVisible();
    await expect(view.getByRole("button", { name: "Start scan" })).toBeEnabled();
});

test("Explorer handoff opens Disk Analyzer without scanning", async ({ page }) => {
    await openDisk(page);
    await page.locator("#navigation").getByRole("button", { name: "Files", exact: true }).click();
    const shortcut = page.getByRole("button", { name: "Analyze current directory" });
    await expect(shortcut).toBeEnabled();
    await shortcut.click();
    const view = page.locator("#storage-studio-view");
    await expect(view.getByLabel("Directory path")).toHaveValue("C:\\Data");
    expect(await page.evaluate(() => window.__diskMock.calls.filter(call => call.command === "storage_scan_directory").length)).toBe(0);
});
test("legacy Duplicate Finder hands off a typed path without scanning", async ({ page }) => {
    await openDisk(page);
    await page.getByRole("button", { name: "Duplicates", exact: true }).click();
    await page.locator("#duplicates-root").fill("D:\\Archive ");
    await page.getByRole("button", { name: "Show folder sizes" }).click();
    await expect(page.locator("#storage-studio-view").getByLabel("Directory path")).toHaveValue("D:\\Archive ");
    expect(await page.evaluate(() => window.__diskMock.calls.filter(call => call.command === "storage_scan_directory").length)).toBe(0);
});
