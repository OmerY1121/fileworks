"use strict";

const { test, expect } = require("../fixtures.cjs");
const { installWorkspaceMock } = require("../workspace-mock.cjs");

test("requires both acknowledgements and publishes only by reviewed ID", async ({ page }) => {
    await installWorkspaceMock(page);
    await page.goto("/");
    await page.evaluate(() => {
        const invoke = window.__TAURI__.core.invoke;
        window.__TAURI__.core.invoke = async (command, args) => {
            if (command === "delivery_prepare") {
                return {
                    id: 42,
                    output: "C:/Dest/approved.zip",
                    sender: {
                        files: [{ output: "report.docx", findings: [{ kind: "document_metadata" }] }],
                        exclusions: ["private.txt"],
                        findings: true,
                        unscanned: ["report.docx"]
                    },
                    receipt: { files: [{ path: "report.docx", bytes: 5 }] }
                };
            }
            if (command === "delivery_publish") {
                window.deliveryRequest = args;
                return { path: "C:/Dest/approved.zip", receipt_id: "example", journal_error: null };
            }
            return invoke(command, args);
        };
    });
    await page.getByRole("button", { name: "Delivery packages", exact: true }).click();
    const view = page.getByRole("region", { name: "Delivery packages", exact: true });
    await view.getByRole("button", { name: "Review new package" }).click();
    await expect(view.locator("#delivery-output")).toContainText("C:/Dest/approved.zip");
    await expect(view.locator("#delivery-files")).toContainText("Incomplete scan coverage");
    await expect(view.locator("#delivery-exclusions")).toContainText("private.txt");
    const approve = view.getByRole("button", { name: "Approve and create ZIP" });
    await expect(approve).toBeDisabled();
    await view.getByLabel("I reviewed the findings.").check();
    await expect(approve).toBeDisabled();
    await view.getByLabel("I accept the listed scan limits.").check();
    await approve.click();
    await expect(view.getByRole("status")).toContainText("Created C:/Dest/approved.zip");
    expect(await page.evaluate(() => window.deliveryRequest)).toEqual({
        id: 42, acknowledgement: { findings: true, incomplete_scan: true }
    });
});

test("recipient view reports changed content and checks independent trust evidence", async ({ page }) => {
    await installWorkspaceMock(page);
    await page.goto("/");
    await page.evaluate(() => {
        const invoke = window.__TAURI__.core.invoke;
        window.__TAURI__.core.invoke = async (command, args) => {
            if (command !== "delivery_verify") return invoke(command, args);
            window.deliveryEvidence = args;
            return {
                view: {
                    receipt_id: "example",
                    receipt: { files: [{ path: "drawing.png", bytes: 1 }] },
                    discrepancies: [{ path: "drawing.png", issue: "changed" }]
                },
                sender_signature_verified: true
            };
        };
    });
    await page.getByRole("button", { name: "Delivery packages", exact: true }).click();
    const view = page.getByRole("region", { name: "Delivery packages", exact: true });
    await view.getByLabel("Expected receipt ID (optional)").fill("test-id");
    await view.getByText("Verify a sender signature", { exact: true }).click();
    await view.getByLabel("Trusted sender public key").fill("key");
    await view.getByLabel("Detached signature").fill("signature");
    await view.getByRole("button", { name: "Choose ZIP and verify" }).click();
    await expect(view.locator("#delivery-recipient")).toContainText("drawing.png (1 bytes) — changed");
    await expect(view.locator("#delivery-recipient")).toContainText("Sender signature verified.");
    expect(await page.evaluate(() => window.deliveryEvidence)).toEqual({
        expected: "test-id", senderKey: "key", signature: "signature"
    });
});

test("Explorer opens review and updater launches only after explicit confirmation", async ({ page }) => {
    await installWorkspaceMock(page, [], {
        location: { directory: "C:/Documents", selected_name: "Özet.txt" },
        updates: true
    });
    await page.goto("/");
    await expect(page.getByRole("region", { name: "Delivery packages", exact: true })).toBeVisible();
    await expect(page.locator("#delivery-explorer")).toHaveText("Özet.txt");
    await page.evaluate(() => {
        const invoke = window.__TAURI__.core.invoke;
        window.__TAURI__.core.invoke = async (command, args) => {
            if (command === "signed_update_review") {
                return { id: 42, manifest: { version: "0.9.1", channel: "beta" } };
            }
            if (command === "signed_update_install") {
                window.updateRequest = args;
                return { launched: true };
            }
            return invoke(command, args);
        };
    });
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const install = page.getByRole("button", { name: "Close FileWorks and install" });
    await expect(install).toBeDisabled();
    await page.getByRole("button", { name: "Choose update files" }).click();
    await expect(page.locator("#signed-update-status")).toHaveText("Verified FileWorks 0.9.1 (beta).");
    expect(await page.evaluate(() => window.updateRequest)).toBeUndefined();
    await install.click();
    expect(await page.evaluate(() => window.updateRequest)).toEqual({ id: 42 });
});
