"use strict";

const { test, expect } = require("../fixtures.cjs");
const nav = (page, id) => page.locator(`#navigation [data-page="${id}"]`);
const home = async page => {
    await page.goto("/");
    await nav(page, "home").click();
    return page.locator("#module-view");
};

test("all original tools remain in three navigation groups", async ({ page }) => {
    await page.goto("/");
    const groups = page.locator("#navigation [role=group]");
    await expect(groups).toHaveCount(3);
    expect(await groups.evaluateAll(nodes => nodes.map(node => Array.from(
        node.querySelectorAll("[data-page]"), button => button.dataset.page
    )))).toEqual([
        ["home", "explorer", "archive-studio", "storage-studio", "compare", "duplicates", "hash"],
        ["compare-studio", "fileflow", "delivery-guard"],
        ["queue", "history", "recovery", "settings"]
    ]);
    await expect(nav(page, "explorer")).toHaveAttribute("aria-current", "page");
    expect(await nav(page, "fileflow").locator("svg").innerHTML())
        .not.toBe(await nav(page, "queue").locator("svg").innerHTML());
    await expect(page.locator(".brand-icon use")).toHaveAttribute("href","#fw-icon-brand");
    for(const sheet of ["fw-tools","fw-dock"]){
        const dimensions=await page.locator("#"+sheet).evaluate(async el=>{
            const image=new Image();
            image.src=el.getAttribute("href");
            await image.decode();
            return [image.naturalWidth,image.naturalHeight];
        });
        expect(dimensions).toEqual([1254,1254]);
    }
});

test("buttons show a pressed state and respect reduced motion", async ({ page }) => {
    const view = await home(page);
    const card = view.getByRole("button", { name: "Open Files" });
    await card.hover();
    await page.mouse.down();
    await expect(card).toHaveCSS("transform", "matrix(1, 0, 0, 1, 0, 1)");
    await page.mouse.up();
    await expect(page.locator("#explorer-view")).toBeVisible();

    await page.emulateMedia({ reducedMotion: "reduce" });
    await nav(page, "home").click();
    await card.hover();
    await page.mouse.down();
    await expect(card).toHaveCSS("transform", "none");
    await page.mouse.up();
    await expect(page.locator("#explorer-view")).toBeVisible();
});

test("dashboard provides all thirteen destinations without placeholders", async ({ page }) => {
    const view = await home(page);
    await expect(view).toBeVisible();
    await expect(view.locator(".dashboard-tool")).toHaveCount(13);
    await expect(view.getByRole("status")).toHaveText("13 tools");
    await expect(view).not.toContainText("Backend integration pending");
});

test("dashboard search is case insensitive and clears empty results", async ({ page }) => {
    const view = await home(page);
    const search = view.getByLabel("Find a tool");
    await search.fill("  ARCHIVE  ");
    await expect(view.locator(".dashboard-tool:visible")).toHaveCount(1);
    await expect(view.getByRole("button", { name: "Open Archives" })).toBeVisible();
    await search.fill("does-not-exist");
    await expect(view.getByRole("status")).toHaveText("No tools found.");
    await view.getByRole("button", { name: "Clear", exact: true }).click();
    await expect(search).toBeFocused();
    await expect(view.locator(".dashboard-tool:visible")).toHaveCount(13);
});

test("dashboard search matches descriptions and Escape resets it", async ({ page }) => {
    const view = await home(page);
    const search = view.getByLabel("Find a tool");
    await search.fill("hashes");
    await expect(view.getByRole("button", { name: "Open File checksums" })).toBeVisible();
    await expect(view.locator(".dashboard-tool:visible")).toHaveCount(1);
    await search.press("Escape");
    await expect(search).toHaveValue("");
    await expect(view.locator(".dashboard-tool:visible")).toHaveCount(13);
});

test("dashboard destinations open the same views as the sidebar", async ({ page }) => {
    const view = await home(page);
    for (const id of ["explorer", "compare", "duplicates", "hash", "compare-studio", "archive-studio", "storage-studio", "fileflow", "delivery-guard", "queue", "history", "recovery", "settings"]) {
        await view.locator(`[data-dashboard-page="${id}"]`).click();
        await expect(page.locator(`#${id}-view`)).toBeVisible();
        await expect(nav(page, id)).toHaveAttribute("aria-current", "page");
        await expect(view).toBeHidden();
        await nav(page, "home").click();
    }
});

test("keyboard skip link and navigation move focus into the workspace", async ({ page }) => {
    await page.goto("/");
    await page.locator(".workspace-skip").focus();
    await page.keyboard.press("Enter");
    await expect(page.locator("#page-title")).toBeFocused();
    await nav(page, "home").focus();
    await page.keyboard.press("Enter");
    await expect(page.locator("#page-title")).toBeFocused();
    await expect(page.locator("#page-title")).toHaveText("Home");
    const card = page.getByRole("button", { name: "Open Compare and merge", exact: true });
    await card.focus();
    await page.keyboard.press("Enter");
    await expect(page.locator("#compare-studio-view")).toBeVisible();
    await expect(page.locator("#page-title")).toBeFocused();
});

test("narrow dashboard retains tool labels and does not overflow horizontally", async ({ page }) => {
    await page.setViewportSize({ width: 620, height: 740 });
    const view = await home(page);
    await expect(nav(page, "compare-studio")).toHaveAccessibleName("Compare and merge");
    await expect(view.getByRole("button", { name: "Open Compare and merge" })).toBeVisible();
    expect(await page.locator(".workspace").evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
});

test("dashboard follows light and dark theme preferences", async ({ page }) => {
    await page.goto("/");
    await nav(page, "settings").click();
    await page.locator('[data-theme-choice="dark"]').click();
    await nav(page, "home").click();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
    const card = page.locator(".dashboard-tool").first();
    const dark = await card.evaluate(el => getComputedStyle(el).backgroundColor);
    await nav(page, "settings").click();
    await page.locator('[data-theme-choice="light"]').click();
    await nav(page, "home").click();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
    expect(await card.evaluate(el => getComputedStyle(el).backgroundColor)).not.toBe(dark);
});

test("page help opens the relevant guide section without navigating away", async ({page}) => {
    await page.goto("/");
    await nav(page, "storage-studio").click();
    await page.locator("#page-help").click();
    await expect(page.locator("#fw-guide h2")).toHaveText("What’s taking up space?");
    const topics = page.getByRole("combobox", {name:"Topic",exact:true});
    await expect(topics).toHaveValue("Disk tools");
    await topics.selectOption({index: 7});
    await expect(page.locator("#fw-guide h2")).toHaveText("If an operation stops");
    await expect(page.locator("#fw-guide")).toContainText("8 / 8");
    await topics.selectOption({index: 0});
    await expect(page.locator("#fw-guide h2")).toHaveText("Getting started");
    await page.keyboard.press("Escape");
    await expect(page.locator("#fw-guide")).not.toBeVisible();
    await expect(page.locator("#storage-studio-view")).toBeVisible();
    await expect(page.locator("#page-help")).toBeFocused();
});

test("favorites persist and recent tools only appear once per session", async ({page}) => {
    const view = await home(page);
    const pin = view.getByRole("button", {name:"Favorite: Archives"});
    await pin.click();
    const saved = view.getByRole("region", {name:"Favorites"});
    await expect(saved.locator(".dashboard-tool")).toHaveCount(1);
    await page.reload();
    await nav(page, "compare").click();
    await nav(page, "home").click();
    await expect(saved.locator(".dashboard-tool")).toHaveCount(1);
    await expect(view.getByRole("region", {name:"Recently used"})).toContainText("Compare");
    await expect(view.locator(".dashboard-tool")).toHaveCount(13);
    await pin.click();
    await expect(saved).toBeHidden();
});

test("recent tools show the latest first and stay in order when unpinned", async ({page}) => {
    const view = await home(page);
    for (const id of ["archive-studio", "hash", "compare", "hash", "home"]) await nav(page,id).click();
    const recent = view.getByRole("region", {name:"Recently used"}).locator("strong");
    await expect(recent).toHaveText(["File checksums", "Compare", "Archives"]);
    const pin=view.getByRole("button",{name:"Favorite: Compare", exact:true});
    await pin.click();
    await expect(recent).toHaveText(["File checksums", "Archives"]);
    await pin.click();
    await expect(recent).toHaveText(["File checksums", "Compare", "Archives"]);
});
