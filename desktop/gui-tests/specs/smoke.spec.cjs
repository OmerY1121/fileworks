"use strict";

const {
    test,
    expect,
    openArchiveStudio
} = require("../fixtures.cjs");

test("loads Fileonaut without JavaScript runtime errors", async ({ page }) => {
    const response = await page.goto("/");

    expect(response.ok()).toBe(true);

    await expect(page).toHaveTitle("Fileonaut");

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
        page.locator("#page-title")
    ).toHaveText("Archives");

    await expect(
        view.locator(".fw-archive-card")
    ).toHaveCount(3);
    const advanced = view.locator(".fw-archive-advanced");
    await expect(advanced.locator("button")).toHaveCount(5);
    await expect(advanced.locator("button:visible")).toHaveCount(0);

    await expect(
        page.locator("#explorer-view")
    ).toBeHidden();
});

test("renders all eight archive operation panels", async ({ page }) => {
    const view = await openArchiveStudio(page);

    const operations = [
        "Create archive",
        "Extract files",
        "Archive contents",
        "Archive risks",
        "Compare archives",
        "Archive checksums",
        "Extraction preview",
        "Compression suggestions"
    ];

    for (const title of operations) {
        const basic = view.locator(".fw-archive-card-title").filter({ hasText: title });
        if (await basic.count()) {
            await basic.click();
        } else {
            const operation = view.locator(".fw-archive-advanced .fw-archive-nav-button")
                .filter({ hasText: title });
            await expect(operation).toBeHidden();
            await view.locator(".fw-archive-advanced summary").click();
            await operation.click();
        }

        await expect(
            view.locator(".fw-archive-panel-title")
        ).toHaveText(title);

        await expect(
            view.locator(".fw-archive-form")
        ).toHaveCount(
            title === "Archive checksums" ? 2 : 1
        );

        await expect(
            view.locator(".fw-archive-placeholder")
        ).toHaveCount(0);

        await view.locator(".fw-archive-back").click();

        await expect(
            view.locator(".fw-archive-card")
        ).toHaveCount(3);
    }
});

test("switches between Archive Studio and Operation Queue", async ({ page }) => {
    const view = await openArchiveStudio(page);

    await page.getByRole("button", {
        name: "Queue", exact: true
    }).click();

    await expect(view).toBeHidden();

    await expect(
        page.locator("#queue-view")
    ).toBeVisible();

    await page.getByRole("button", {
        name: /Archives/i
    }).click();

    await expect(view).toBeVisible();

    await expect(
        page.locator("#queue-view")
    ).toBeHidden();
});

test("supports keyboard navigation between archive panels", async ({ page }) => {
    const view = await openArchiveStudio(page);

    const create = view.locator(".fw-archive-card")
        .filter({ hasText: "Create archive" });

    await create.focus();
    await expect(create).toBeFocused();

    await page.keyboard.press("Enter");

    await expect(
        view.locator(".fw-archive-panel-title")
    ).toHaveText("Create archive");

    const back = view.locator(".fw-archive-back");

    await back.focus();
    await page.keyboard.press("Enter");

    await expect(
        view.locator(".fw-archive-card")
    ).toHaveCount(3);
    const summary = view.locator(".fw-archive-advanced summary");
    await summary.focus();
    await page.keyboard.press("Enter");
    await expect(view.locator(".fw-archive-advanced button:visible")).toHaveCount(5);
});
