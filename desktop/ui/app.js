"use strict";

const modules = [
    ["home", fwText("Home"), "home", fwText("Your FileWorks workspace.")],
    ["explorer", fwText("File Explorer"), "folder", fwText("Browse and manage files.")],
    ["compare", fwText("Compare"), "compare", fwText("Compare file contents and directories.")],
    ["compare-studio", fwText("Compare & Merge Studio"), "columns", fwText("Compare and merge local files and folders.")],
    ["duplicates", fwText("Duplicates"), "duplicates", fwText("Find duplicate files.")],
    ["hash", fwText("Hash Tools"), "hash", fwText("Calculate and verify file hashes.")],
    ["archive-studio", fwText("Archive Studio"), "archive", fwText("Create, inspect and verify archives.")],
    ["storage-studio", fwText("Storage Studio"), "storage", fwText("Analyze and manage local storage.")],
    ["fileflow", fwText("FileFlow Automation"), "flow", fwText("Build and preview local workflows with blocks.")],
    ["delivery-guard", "DeliveryGuard", "archive", fwText("Review, verify and update delivery packages.")],
    ["queue", fwText("Operation Queue"), "queue", fwText("Monitor file operations.")],
    ["history", fwText("History"), "history", fwText("Review recorded operations.")],
    ["recovery", fwText("Recovery"), "recovery", fwText("Inspect and recover file operations.")],
    ["settings", fwText("Settings"), "settings", fwText("Configure FileWorks.")]
];

// Keep all tools reachable without mode switches or extra backend requests.
const navigationGroups = [
    [fwText("Basic tools"), ["home", "explorer", "archive-studio", "storage-studio", "compare", "duplicates", "hash"]],
    [fwText("Advanced studios"), ["compare-studio", "fileflow", "delivery-guard"]],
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

    byId("module-title").textContent = module[1];
    byId("module-icon").innerHTML = icon(module[2]);
    byId("module-description").textContent =
        fwText("Choose a tool to work with your local files.");

    byId("workspace-status").textContent =
        id === "explorer"
            ? fwText("No directory selected")
            : id === "settings"
                ? fwText("Workspace preferences")
                : toolPages.includes(id)
                    ? module[1]
                    : fwText("Workspace overview");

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
            const short = { explorer: fwText("Files"), "archive-studio": fwText("Archives"),
                "storage-studio": fwText("Storage"), "compare-studio": fwText("Compare and merge"),
                fileflow: "FileFlow", hash: fwText("Verify a file") };
            label.textContent = short[id] || title;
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
function filterDashboard() {
    const query = byId("dashboard-search").value.trim().toLocaleLowerCase(globalThis.fileWorksLocale);
    let visible = 0;
    for (const { section, cards } of dashboardSections) {
        let count = 0;
        for (const { button, search } of cards) {
            button.hidden = !search.includes(query);
            if (!button.hidden) count++;
        }
        section.hidden = count === 0;
        visible += count;
    }
    byId("dashboard-status").textContent = visible === 0
        ? fwText("No matching tools. Try another search.")
        : fwText("{} {} available", (visible), (fwText(visible === 1 ? "tool" : "tools")));
    byId("dashboard-clear").disabled = byId("dashboard-search").value.length === 0;
}

function buildDashboard() {
    const fragment = document.createDocumentFragment();
    for (const [name, ids] of navigationGroups) {
        const section = document.createElement("section");
        section.className = "dashboard-group";
        section.setAttribute("aria-label", name);
        const heading = document.createElement("h2");
        heading.textContent = name;
        const grid = document.createElement("div");
        grid.className = "dashboard-grid";
        const cards = [];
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
            cards.push({ button, search: `${title} ${description} ${name}`.toLocaleLowerCase(globalThis.fileWorksLocale) });
            grid.append(button);
        }
        section.append(heading, grid);
        dashboardSections.push({ section, cards });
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
    filterDashboard();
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
