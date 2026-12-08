"use strict";

const icons = {
    storage: '<rect x="3" y="5" width="18" height="14" rx="3"/><path d="M3 14h18M7 17h.01M11 17h.01"/>',
    home: '<path d="m3 10 9-7 9 7v10H3z"/><path d="M9 20v-7h6v7"/>',
    folder: '<path d="M3 7V5h7l2 3h9v12H3z"/>',
    files: '<rect x="3" y="3" width="11" height="15" rx="2"/><path d="M17 7h4v14H7"/>',
    copy: '<rect x="8" y="8" width="13" height="13" rx="2"/><path d="M16 5V3H3v13h2"/>',
    hash: '<path d="M9 3 6 21M18 3l-3 18M3 9h18M3 15h18"/>',
    queue: '<path d="M8 5h13M8 12h13M8 19h13M3 5h1M3 12h1M3 19h1"/>',
    history: '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l4 2"/>',
    recovery: '<path d="M4 10a8 8 0 1 1 2 8M4 4v6h6"/>',
    settings: '<circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="3"/><path d="M12 1v3M12 20v3M1 12h3M20 12h3"/>',
    back: '<path d="m12 5-7 7 7 7M5 12h14"/>',
    up: '<path d="m5 12 7-7 7 7M12 5v14"/>',
    columns: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M12 4v16"/>',
    scissors: '<circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="m8 8 13 13M8 16 21 3"/>',
    edit: '<path d="m4 16 12-12 4 4L8 20H4z"/>',
    trash: '<path d="M3 6h18M9 6V3h6v3M6 6l1 15h10l1-15M10 10v7M14 10v7"/>',
    sun: '<circle cx="12" cy="12" r="4"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M5 19l2-2M17 7l2-2"/>',
    moon: '<path d="M20 15A9 9 0 0 1 9 4a9 9 0 1 0 11 11z"/>'
};

function icon(name) {
    return `<svg viewBox="0 0 24 24"
        fill="none" stroke="currentColor"
        stroke-width="1.7" stroke-linecap="round"
        stroke-linejoin="round" aria-hidden="true">
        ${icons[name] || ""}
    </svg>`;
}

const modules = [
    ["home", "Home", "home", "Your FileWorks workspace."],
    ["explorer", "File Explorer", "folder", "Browse and manage files."],
    ["compare", "Compare", "files", "Compare file contents and directories."],
    ["duplicates", "Duplicates", "copy", "Find duplicate files."],
    ["hash", "Hash Tools", "hash", "Calculate and verify file hashes."],
    ["archive-studio", "Archive Studio", "files", "Create, inspect and verify archives."],
    ["storage-studio", "Storage Studio", "storage", "Analyze and manage local storage."],
    ["queue", "Operation Queue", "queue", "Monitor file operations."],
    ["history", "History", "history", "Review recorded operations."],
    ["recovery", "Recovery", "recovery", "Inspect and recover file operations."],
    ["settings", "Settings", "settings", "Configure FileWorks."]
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

    byId("page-title").textContent = module[1];
    byId("explorer-view").hidden = id !== "explorer";
    byId("settings-view").hidden = id !== "settings";

    const toolPages = ["hash", "compare", "duplicates", "archive-studio", "storage-studio", "queue", "history", "recovery"];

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
        `${module[3]} Backend integration pending.`;

    byId("workspace-status").textContent =
        id === "explorer"
            ? "No directory selected"
            : id === "settings"
                ? "Workspace preferences"
                : toolPages.includes(id)
                    ? module[1]
                    : "Module preview";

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

function buildNavigation() {
    for (const [id, title, symbol] of modules) {
        const button = document.createElement("button");
        const label = document.createElement("span");

        button.className = "nav-button";
        button.dataset.page = id;
        button.title = title;
        button.setAttribute("aria-label", title);

        button.innerHTML = icon(symbol);

        label.textContent = title;
        button.append(label);

        button.addEventListener("click", () => selectPage(id));

        byId("navigation").append(button);
    }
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

    byId("theme-toggle").title = `Theme: ${theme}`;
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

async function connectBackend() {
    if (!window.__TAURI__?.core?.invoke) {
        byId("connection").textContent = "Browser preview";
        return;
    }

    try {
        const version =
            await window.__TAURI__.core.invoke("app_version");

        byId("version").textContent = `v${version}`;
        byId("connection").textContent = "Core connected";
    } catch {
        byId("connection").textContent = "Core unavailable";
    }
}

renderIcons();
buildNavigation();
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

byId("settings-dual-pane").addEventListener("change", event => {
    if (event.target.checked !== dualPane) {
        byId("dual-toggle").click();
    }
});
