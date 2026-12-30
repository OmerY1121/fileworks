"use strict";

const { test, expect } = require("../fixtures.cjs");

async function openStudio(page) {
    await page.goto("/");
    await page.getByRole("button", { name: "Disk tools", exact: true }).click();
    const view = page.locator("#storage-studio-view");
    await expect(view).toBeVisible();
    return view;
}

test("Storage Studio opens independently of existing modules", async ({ page }) => {
    const view = await openStudio(page);
    await expect(page.locator("#page-title")).toHaveText("Disk tools");
    await expect(view.locator(".fw-storage-card")).toHaveCount(9);
    await expect(page.locator("#explorer-view")).toBeHidden();
    await expect(page.locator("#archive-studio-view")).toBeHidden();
    await expect(page.locator('[data-page="storage-studio"]')).toHaveAttribute("aria-current", "page");
    for (const name of ["Duplicates", "Archives", "Files"]) {
        await page.getByRole("button", { name, exact: true }).click();
        await expect(view).toBeHidden();
        await expect(page.locator("#page-title")).toHaveText(name);
        await page.getByRole("button", { name: "Disk tools", exact: true }).click();
        await expect(view).toBeVisible();
    }
});

test("all feature panels show honest states without a desktop backend", async ({ page }) => {
    const view = await openStudio(page);
    for (const name of ["File and folder sizes", "Disk map", "Disk status", "Duplicate files", "Similar photos", "File changes", "Related files", "Cleanup preview", "Restore files"]) {
        await view.getByRole("button", { name, exact: true }).click();
        await expect(view.locator(".fw-storage-panel-title")).toHaveText(name);
        await expect(view.locator(".fw-storage-notice")).toContainText("No operation has been started.");
        await expect(view.locator(".fw-storage-panel-body button")).toHaveCount(0);
        if (name === "File and folder sizes") await expect(view.locator(".fw-storage-notice")).toContainText("requires the desktop application");
        await view.getByRole("button", { name: "Back to overview" }).click();
        await expect(view.locator(".fw-storage-overview")).toBeVisible();
    }
});

test("Storage Studio supports keyboard activation and return focus", async ({ page }) => {
    const view = await openStudio(page);
    const card = view.getByRole("button", { name: "File and folder sizes", exact: true });
    await card.focus();
    await page.keyboard.press("Enter");
    await expect(view.locator(".fw-storage-panel-title")).toBeFocused();
    await view.getByRole("button", { name: "Back to overview" }).focus();
    await page.keyboard.press("Enter");
    await expect(card).toBeFocused();
});

test("Storage Studio respects dark theme and a narrow window", async ({ page }) => {
    await page.setViewportSize({ width: 800, height: 550 });
    const view = await openStudio(page);
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await page.locator('[data-theme-choice="dark"]').click();
    await page.getByRole("button", { name: "Disk tools", exact: true }).click();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
    const overflow = await view.evaluate(node => node.scrollWidth > node.clientWidth + 1);
    expect(overflow).toBe(false);
    await view.getByRole("button", { name: "Restore files", exact: true }).click();
    await expect(view.locator(".fw-storage-panel-title")).toHaveText("Restore files");
});
