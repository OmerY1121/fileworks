"use strict";

const {
    test,
    expect,
    openArchiveStudio
} = require("../fixtures.cjs");

test("loads FileWorks without JavaScript runtime errors", async ({ page }) => {
    const response = await page.goto("/");

    expect(response.ok()).toBe(true);

    await expect(page).toHaveTitle("FileWorks");

    await expect(
        page.locator(".app-shell")
    ).toBeVisible();

    await expect(
        page.locator("#archive-studio-view")
    ).toBeHidden();
});

test("opens Archive Studio from application navigation", async ({ page }) => {
    const view = await openArchiveStudio(page);

    await expect(
        view.locator(".fw-archive-heading")
    ).toHaveText("Archive Studio");

    await expect(
        view.locator(".fw-archive-card")
    ).toHaveCount(8);

    await expect(
        page.locator("#explorer-view")
    ).toBeHidden();
});

test("renders all eight archive operation panels", async ({ page }) => {
    const view = await openArchiveStudio(page);

    const operations = [
        "Create Archive",
        "Extract Archive",
        "Archive Inspector",
        "Archive X-Ray",
        "Archive Diff",
        "Verified Archive",
        "Extraction Simulator",
        "Compression Advisor"
    ];

    for (const title of operations) {
        await view.locator(".fw-archive-card")
            .filter({ hasText: title })
            .click();

        await expect(
            view.locator(".fw-archive-panel-title")
        ).toHaveText(title);

        await expect(
            view.locator(".fw-archive-form")
        ).toHaveCount(
            title === "Verified Archive" ? 2 : 1
        );

        await expect(
            view.locator(".fw-archive-placeholder")
        ).toHaveCount(0);

        await view.locator(".fw-archive-back").click();

        await expect(
            view.locator(".fw-archive-card")
        ).toHaveCount(8);
    }
});

test("switches between Archive Studio and Operation Queue", async ({ page }) => {
    const view = await openArchiveStudio(page);

    await page.getByRole("button", {
        name: /Operation Queue/i
    }).click();

    await expect(view).toBeHidden();

    await expect(
        page.locator("#queue-view")
    ).toBeVisible();

    await page.getByRole("button", {
        name: /Archive Studio/i
    }).click();

    await expect(view).toBeVisible();

    await expect(
        page.locator("#queue-view")
    ).toBeHidden();
});

test("supports keyboard navigation between archive panels", async ({ page }) => {
    const view = await openArchiveStudio(page);

    const create = view.locator(".fw-archive-card")
        .filter({ hasText: "Create Archive" });

    await create.focus();
    await expect(create).toBeFocused();

    await page.keyboard.press("Enter");

    await expect(
        view.locator(".fw-archive-panel-title")
    ).toHaveText("Create Archive");

    const back = view.locator(".fw-archive-back");

    await back.focus();
    await page.keyboard.press("Enter");

    await expect(
        view.locator(".fw-archive-card")
    ).toHaveCount(8);
});
