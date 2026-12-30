"use strict";

const modules = [
    ["home", fwText("Home"), "home", fwText("Your FileWorks workspace.")],
    ["explorer", fwText("Files"), "folder", fwText("Open two folders side by side.")],
    ["compare", fwText("Compare"), "compare", fwText("Check if two files match.")],
    ["compare-studio", fwText("Compare and merge"), "columns", fwText("Review differences and sync folders.")],
    ["duplicates", fwText("Duplicates"), "duplicates", fwText("Find files with the same content.")],
    ["hash", fwText("File checksums"), "hash", fwText("Calculate and verify file hashes.")],
    ["archive-studio", fwText("Archives"), "archive", fwText("Create, extract or check an archive.")],
    ["storage-studio", fwText("Disk tools"), "storage", fwText("See what’s taking up space.")],
    ["fileflow", fwText("Automation"), "flow", fwText("Set up rules for recurring tasks.")],
    ["delivery-guard", fwText("Delivery packages"), "archive", fwText("Check or update a package.")],
    ["queue", fwText("Queue"), "queue", fwText("See running and pending jobs.")],
    ["history", fwText("History"), "history", fwText("View past operations.")],
    ["recovery", fwText("Recovery"), "recovery", fwText("Check which operations you can undo.")],
    ["settings", fwText("Settings"), "settings", fwText("Language, theme and preferences")]
];

// Keep all tools reachable without mode switches or extra backend requests.
const navigationGroups = [
    [fwText("Tools"), ["home", "explorer", "archive-studio", "storage-studio", "compare", "duplicates", "hash"]],
    [fwText("Advanced"), ["compare-studio", "fileflow", "delivery-guard"]],
    [fwText("Management"), ["queue", "history", "recovery", "settings"]]
];

const byId = id => document.getElementById(id);

function renderIcons() {
    document.querySelectorAll("[data-icon]").forEach(element => {
        element.innerHTML = icon(element.dataset.icon);
    });
}

function readPreference(key, fallback) {
    try {
        return localStorage.getItem(key) || fallback;
    } catch {
        return fallback;
    }
}

function savePreference(key, value) {
    try {
        localStorage.setItem(key, value);
    } catch {
        // Preferences remain available for this session.
    }
}

let activePage = "explorer";

function selectPage(id) {
    const module = modules.find(item => item[0] === id);

    if (!module) return;

    const previousPage = activePage;
    activePage = id;
    if (id === "home") {
        arrangeDashboard();
    } else if (id !== previousPage) {
        recentTools = [id, ...recentTools.filter(tool => tool !== id)].slice(0, 4);
    }
    if (id === "history" && typeof loadHistory === "function") loadHistory();

    byId("page-title").textContent = module[1];
    byId("page-icon").innerHTML = icon(module[2]);
    byId("explorer-view").hidden = id !== "explorer";
    byId("settings-view").hidden = id !== "settings";

    const toolPages = ["hash", "compare", "compare-studio", "duplicates", "archive-studio", "storage-studio", "fileflow", "delivery-guard", "queue", "history", "recovery"];

    for (const page of toolPages) {
        byId(`${page}-view`).hidden = page !== id;
    }

    // Stop hidden Storage panel rendering; backend sessions and cancellation state remain alive.
    const storage = globalThis.FileWorksStorageStudio?.controller();
    if (previousPage === "storage-studio" && id !== "storage-studio") storage?.suspend();
    if (id === "storage-studio" && previousPage !== id) storage?.resume();

    byId("module-view").hidden =
        id === "explorer" ||
        id === "settings" ||
        toolPages.includes(id);


    byId("workspace-status").textContent =
        id === "explorer"
            ? fwText("No directory selected")
            : id === "settings"
                ? fwText("Workspace preferences")
                : toolPages.includes(id)
                    ? module[1]
                    : fwText("Workspace overview");
    if (id === "explorer") document.dispatchEvent(new Event("fileworks:explorer-visible"));

    document.querySelectorAll(".nav-button").forEach(button => {
        const active = button.dataset.page === activePage;

        button.classList.toggle("active", active);

        if (active) {
            button.setAttribute("aria-current", "page");
        } else {
            button.removeAttribute("aria-current");
        }
    });
}

function openWorkspacePage(id) {
    selectPage(id);
    byId("page-title").focus();
}

function buildNavigation() {
    const fragment = document.createDocumentFragment();
    for (const [groupName, ids] of navigationGroups) {
        const group = document.createElement("div");
        group.className = "nav-group";
        group.setAttribute("role", "group");
        group.setAttribute("aria-label", groupName);
        const advanced = ids.includes("fileflow");
        const heading = document.createElement(advanced ? "button" : "div");
        heading.className = "nav-group-heading";
        heading.textContent = groupName;
        if (advanced) {
            const toggle = collapsed => {
                group.classList.toggle("folded", collapsed);
                heading.setAttribute("aria-expanded", String(!collapsed));
            };
            toggle(readPreference("fw.tools.folded", "no") === "yes");
            heading.addEventListener("click", () => {
                const folded = !group.classList.contains("folded");
                toggle(folded);
                savePreference("fw.tools.folded", folded ? "yes" : "no");
            });
        } else heading.setAttribute("aria-hidden", "true");
        group.append(heading);
        for (const id of ids) {
            const [, title, symbol] = modules.find(item => item[0] === id);
            const button = document.createElement("button");
            const label = document.createElement("span");
            button.type = "button";
            button.className = "nav-button";
            button.dataset.page = id;
            button.title = title;
            button.setAttribute("aria-label", title);
            button.innerHTML = icon(symbol);
            label.textContent = title;
            button.append(label);
            button.addEventListener("click", () => openWorkspacePage(id));
            group.append(button);
        }
        fragment.append(group);
    }
    byId("navigation").replaceChildren(fragment);
}

// Create the dashboard once; filter its small fixed catalogue without rebuilding DOM.
const dashboardSections = [];
const dashboardCards = [];
const favorites = new Set(readPreference("fileworks.favorites", "").split(",")
    .filter(id => modules.some(([tool]) => id === tool && id !== "home")));
let recentTools = [];

function arrangeDashboard() {
    const [pinned, recent] = dashboardSections;
    const recentRows = [];
    for (const card of dashboardCards) {
        const { id, pin, title, row, group } = card;
        const saved = favorites.has(id);
        pin.setAttribute("aria-pressed", String(saved));
        pin.title = saved ? fwText("Remove {} from favorites", title) : fwText("Add {} to favorites", title);
        pin.textContent = saved ? "★" : "☆";
        const position = recentTools.indexOf(id);
        if (saved) pinned.grid.append(row);
        else if (position >= 0) recentRows[position] = row;
        else group.grid.append(row);
    }
    recent.grid.append(...recentRows.filter(Boolean));
    filterDashboard();
}

function filterDashboard() {
    const query = byId("dashboard-search").value.trim().toLocaleLowerCase(globalThis.fileWorksLocale);
    let visible = 0;
    for (const { row, search } of dashboardCards) {
        row.hidden = !search.includes(query);
        if (!row.hidden) visible++;
    }
    for (const { section, grid } of dashboardSections) {
        section.hidden = !grid.querySelector(".dashboard-row:not([hidden])");
    }
    byId("dashboard-status").textContent = visible === 0
        ? fwText("No tools found.")
        : fwText(visible === 1 ? "{} tool" : "{} tools", visible);
    byId("dashboard-clear").disabled = byId("dashboard-search").value.length === 0;
}

function buildDashboard() {
    const fragment = document.createDocumentFragment();
    for (const [name, ids] of [[fwText("Favorites"), []], [fwText("Recently used"), []], ...navigationGroups]) {
        const section = document.createElement("section");
        section.className = "dashboard-group";
        section.setAttribute("aria-label", name);
        const heading = document.createElement("h2");
        heading.textContent = name;
        const grid = document.createElement("div");
        grid.className = "dashboard-grid";
        const group = { section, grid };
        for (const id of ids.filter(id => id !== "home")) {
            const [, title, symbol, description] = modules.find(item => item[0] === id);
            const button = document.createElement("button");
            button.type = "button";
            button.className = "dashboard-tool";
            button.dataset.dashboardPage = id;
            button.setAttribute("aria-label", fwText("Open {}", (title)));
            const glyph = document.createElement("span");
            glyph.className = "dashboard-glyph";
            glyph.innerHTML = icon(symbol);
            const copy = document.createElement("span");
            const label = document.createElement("strong");
            label.textContent = title;
            const detail = document.createElement("small");
            detail.textContent = description;
            copy.append(label, detail);
            button.append(glyph, copy);
            button.addEventListener("click", () => openWorkspacePage(id));
            const row = document.createElement("div");
            row.className = "dashboard-row";
            const pin = document.createElement("button");
            pin.type = "button";
            pin.className = "dashboard-pin";
            pin.setAttribute("aria-label", fwText("Favorite: {}", title));
            pin.addEventListener("click", () => {
                if (favorites.has(id)) favorites.delete(id);
                else favorites.add(id);
                savePreference("fileworks.favorites", [...favorites].join(","));
                arrangeDashboard();
                pin.focus();
            });
            row.append(button, pin);
            const search = `${title} ${description} ${name}`.toLocaleLowerCase(globalThis.fileWorksLocale);
            dashboardCards.push({ id, row, title, pin, group, search });
        }
        section.append(heading, grid);
        dashboardSections.push(group);
        fragment.append(section);
    }
    byId("dashboard-groups").replaceChildren(fragment);
    const search = byId("dashboard-search");
    const clear = () => {
        search.value = "";
        filterDashboard();
        search.focus();
    };
    search.addEventListener("input", filterDashboard);
    search.addEventListener("keydown", event => {
        if (event.key === "Escape" && search.value) {
            event.preventDefault();
            clear();
        }
    });
    byId("dashboard-clear").addEventListener("click", clear);
    arrangeDashboard();
}

let theme = readPreference("fileworks.theme", "system");

function applyTheme(value) {
    if (!["system", "light", "dark"].includes(value)) {
        value = "system";
    }

    theme = value;
    document.documentElement.dataset.theme = theme;
    savePreference("fileworks.theme", theme);

    document.querySelectorAll("[data-theme-choice]")
        .forEach(button => {
            button.setAttribute(
                "aria-pressed",
                String(button.dataset.themeChoice === theme)
            );
        });

    byId("theme-toggle").innerHTML =
        icon(theme === "dark" ? "moon" : "sun");

    byId("theme-toggle").title = fwText("Theme: {}", fwText(theme));
}

let dualPane = readPreference("fileworks.dualPane", "false") === "true";

function applyDualPane(enabled) {
    dualPane = enabled;

    byId("secondary-panel").hidden = !enabled;
    byId("panels").classList.toggle("dual", enabled);
    byId("dual-toggle").setAttribute("aria-pressed", String(enabled));

    savePreference("fileworks.dualPane", String(enabled));
    byId("settings-dual-pane").checked = enabled;
}

async function showLicense() {
    let plan;
    try {
        plan = await window.__TAURI__.core.invoke("license_status");
    } catch {
        plan = "Free";
    }
    const pro = plan === "Pro" || plan === "Beta";
    const personal = pro || plan === "Personal";
    byId("license-plan").textContent = "FileWorks " + (personal ? plan : "Free");
    const planLink = document.getElementById("plan-link");
    if (planLink) planLink.hidden = pro;
    byId("fileflow-license").hidden = pro;
    byId("delivery-guard-license").hidden = pro;
    for (const id of ["fileflow-editor", "fileflow-library", "delivery-full", "delivery-delta", "delivery-apply"]) {
        byId(id).disabled = !pro;
    }
    // Studio creates its selector dynamically.
    const mode = document.querySelector("#compare-studio-view #fw-cs-mode");
    if (mode) {
        for (const option of mode.options) {
            if (!["file", "recovery"].includes(option.value)) {
                option.disabled = !personal;
                option.textContent = option.textContent.replace(/ \(Personal\)$/, "") + (personal ? "" : " (Personal)");
            }
        }
    }
}

async function connectBackend() {
    if (!window.__TAURI__?.core?.invoke) {
        byId("connection").textContent = fwText("Browser preview");
        return;
    }

    try {
        const version =
            await window.__TAURI__.core.invoke("app_version", { locale: globalThis.fileWorksLocale });

        byId("version").textContent = `v${version}`;
        byId("connection").textContent = fwText("Core connected");
    } catch {
        byId("connection").textContent = fwText("Core unavailable");
    }
}

renderIcons();
buildNavigation();
buildDashboard();
selectPage("explorer");
applyTheme(theme);
applyDualPane(dualPane);

byId("dual-toggle").addEventListener("click", () => {
    applyDualPane(!dualPane);
});

byId("theme-toggle").addEventListener("click", () => {
    const choices = ["system", "light", "dark"];
    applyTheme(choices[(choices.indexOf(theme) + 1) % choices.length]);
});

document.querySelectorAll("[data-theme-choice]")
    .forEach(button => {
        button.addEventListener("click", () => {
            applyTheme(button.dataset.themeChoice);
        });
    });

connectBackend();
document.addEventListener("DOMContentLoaded", () => {
    if (window.__TAURI__?.core?.invoke) showLicense();
});

byId("settings-dual-pane").addEventListener("change", event => {
    if (event.target.checked !== dualPane) {
        byId("dual-toggle").click();
    }
});
