"use strict";

const {
    test: base,
    expect
} = require("@playwright/test");

const test = base.extend({
    pageErrors: [
        async ({ page }, use) => {
            const errors = [];

            page.on("pageerror", error => {
                errors.push(error.message);
            });

            await use(errors);

            expect(
                errors,
                "Unexpected JavaScript runtime errors"
            ).toEqual([]);
        },
        { auto: true }
    ]
});

async function openArchiveStudio(page) {
    await page.goto("/");

    await page.getByRole("button", {
        name: /Archive Studio/i
    }).click();

    const view = page.locator("#archive-studio-view");

    await expect(view).toBeVisible();

    return view;
}

module.exports = {
    test,
    expect,
    openArchiveStudio
};
