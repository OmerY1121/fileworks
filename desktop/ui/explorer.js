"use strict";

const explorerInvoke =
    window.__TAURI__?.core?.invoke;

let explorerHome = null;
let activeExplorerPanel = null;

function formatFileSize(bytes) {
    if (bytes === null) return "—";

    const units = ["B", "KB", "MB", "GB", "TB"];
    let index = 0;

    while (bytes >= 1024 && index < units.length - 1) {
        bytes /= 1024;
        index++;
    }

    return `${Number(bytes.toFixed(1))} ${units[index]}`;
}

function formatFileDate(timestamp) {
    if (timestamp === null) return "—";

    return new Date(timestamp * 1000)
        .toLocaleDateString(globalThis.fileWorksLocale);
}

class ExplorerPanel {
    constructor(id) {
        this.element = document.getElementById(id);
        this.list = this.element.querySelector(".file-list");
        this.input = this.element.querySelector(".path-input");
        this.status = this.element.querySelector(".panel-status");

        this.current = null;
        this.parent = null;
        this.entries = [];
        this.selected = null;
        this.marked = new Set();
        this.anchor = null;
        this.history = [];
        this.busy = false;

        this.element.addEventListener("pointerdown", () => {
            this.activate();
        });

        this.element.addEventListener("focusin", () => {
            this.activate();
        });

        this.element.querySelector(".path-form")
            .addEventListener("submit", event => {
                event.preventDefault();

                const path = this.input.value;

                if (path.trim()) this.navigate(path);
            });

        this.button("back").addEventListener("click", () => {
            this.goBack();
        });

        this.button("up").addEventListener("click", () => {
            if (this.parent) this.navigate(this.parent);
        });

        this.button("refresh").addEventListener("click", () => {
            if (this.current) {
                this.navigate(this.current, false);
            }
        });

        this.button("open").addEventListener("click", () => {
            this.openSelected();
        });

        this.updateControls();
    }

    button(action) {
        return this.element.querySelector(
            `[data-action="${action}"]`
        );
    }

    activate() {
        activeExplorerPanel?.element
            .classList.remove("active-panel");

        activeExplorerPanel = this;

        this.element.classList.add("active-panel");

        this.refreshWorkspaceStatus();

        document.dispatchEvent(
            new Event("fileworks:selection")
        );
    }

    selectionText() {
        if (!this.marked.size) return "";
        return this.marked.size === 1 ? fwText(" · 1 selected")
            : fwText(" · {} selected", this.marked.size);
    }

    refreshWorkspaceStatus() {
        if (activeExplorerPanel !== this) return;
        if (byId("explorer-view").hidden) return;

        byId("workspace-status").textContent =
            this.current
                ? fwText("{} items{}", this.entries.length, this.selectionText())
                : fwText("No directory selected");
    }

    updateControls() {
        document.dispatchEvent(
            new Event("fileworks:selection")
        );

        const unavailable = !explorerInvoke || this.busy;

        this.input.disabled = unavailable;
        if (this.searchInput) this.searchInput.disabled = unavailable;

        this.element.querySelector(
            '.path-form button'
        ).disabled = unavailable;

        this.button("back").disabled =
            unavailable || !this.history.length;

        this.button("up").disabled =
            unavailable || !this.parent;

        this.button("refresh").disabled =
            unavailable || !this.current;

        this.button("open").disabled =
            unavailable ||
            !["directory","file"].includes(this.selected?.kind) ||
            !this.selected?.path;
    }

    async navigate(path, recordHistory = true) {
        if (!explorerInvoke || this.busy) return false;

        this.busy = true;
        this.status.textContent = fwText("Loading directory...");
        this.updateControls();

        try {
            const listing = await explorerInvoke(
                "list_directory",
                { path }
            );

            if (
                recordHistory &&
                this.current &&
                this.current !== listing.path
            ) {
                this.history.push(this.current);
            }

            this.current = listing.path;
            this.parent = listing.parent;
            this.entries = listing.entries;
            this.allEntries = listing.entries;
            this.skipped = listing.skipped;
            this.onDirectory?.();
            this.marked.clear();
            this.anchor = null;
            this.selected = null;

            this.input.value = this.current;

            this.render();

            this.status.textContent =
                fwText("{} items", (this.entries.length)) +
                (listing.skipped
                    ? fwText(" · {} inaccessible entries", (listing.skipped))
                    : "");

            this.refreshWorkspaceStatus();

            return true;
        } catch (error) {
            if (this.current) this.input.value = this.current;
            this.status.textContent = fwText("Error: {}", fwText(String(error)));
            return false;
        } finally {
            this.busy = false;
            this.updateControls();
        }
    }

    async goBack() {
        const path = this.history.at(-1);

        if (!path) return;

        if (await this.navigate(path, false)) {
            this.history.pop();
            this.updateControls();
        }
    }

    openSelected() {
        if (this.selected?.kind==="file" && /[.](zip|7z|rar|001|z01)$/i.test(this.selected.path)) {
            globalThis.fwWorkspace.browseArchive(this);
            return;
        }
        if (globalThis.FileWorksArchiveExplorer?.external(this.selected)) {
            globalThis.FileWorksArchiveExplorer.helper(this, false);
            return;
        }
        if (globalThis.FileWorksArchiveExplorer?.isArchive(this.selected)) {
            globalThis.FileWorksArchiveExplorer.quick(this, "inspect");
            return;
        }
        if (
            this.selected?.kind === "directory" &&
            this.selected.path
        ) {
            this.navigate(this.selected.path);
        } else if (this.selected?.kind === "file") {
            globalThis.fwWorkspace.open(this, "open");
        }
    }

    select(entry, row, event = {}) {
        const additive = event.ctrlKey || event.metaKey;
        if (!additive) this.marked.clear();
        if (event.shiftKey && this.anchor) {
            const a = this.entries.indexOf(this.anchor);
            const b = this.entries.indexOf(entry);
            for (const item of this.entries.slice(Math.min(a,b), Math.max(a,b)+1)) {
                if (item.path && ["file", "directory"].includes(item.kind)) this.marked.add(item);
            }
        } else {
            this.anchor = entry;
            if (this.marked.has(entry)) this.marked.delete(entry);
            else this.marked.add(entry);
        }
        // Single-file commands must never act on a subset of a group.
        this.selected = this.marked.size === 1 ? [...this.marked][0] : null;
        this.refreshSelection();
        this.activate();
        this.updateControls();
    }

    refreshSelection() {
        this.status.querySelector(".selection-count")?.remove();
        if (this.marked.size) {
            const count = document.createElement("span");
            count.className = "selection-count";
            count.textContent = this.selectionText();
            this.status.append(count);
        }
        this.list.querySelectorAll(".file-row").forEach((item, index) => {
            const pressed = this.marked.has(this.entries[index]);
            item.classList.toggle("selected", pressed);
            item.setAttribute("aria-pressed", String(pressed));
        });
    }

    render() {
        this.list.replaceChildren();

        if (!this.entries.length) {
            this.showMessage(fwText("This directory is empty."));
            return;
        }

        const fragment = document.createDocumentFragment();

        for (const entry of this.entries) {
            const row = document.createElement("button");

            row.className = "file-row";
            row.dataset.kind = entry.kind;
            row.setAttribute("aria-pressed", "false");
            row.title = entry.name;

            const name = document.createElement("span");
            name.className = "file-name";

            name.innerHTML = icon(
                entry.kind === "directory" ? "folder" : "file"
            );

            const label = document.createElement("span");

            label.textContent = entry.name +
                (entry.kind === "link" ? " (link)" : "");

            name.append(label);

            const size = document.createElement("span");
            size.className = "file-size";
            size.textContent = formatFileSize(entry.bytes);

            const modified = document.createElement("span");
            modified.className = "file-modified";
            modified.textContent =
                formatFileDate(entry.modified);

            row.append(name, size, modified);
            globalThis.fwWorkspace?.decorate(row,entry);

            row.addEventListener("click", event => {
                this.select(entry, row, event);
            });

            row.addEventListener("dblclick", () => {
                this.openSelected();
            });

            row.addEventListener("contextmenu", event => {
                const integration = globalThis.FileWorksArchiveExplorer;

                if (!integration
                    || this.busy
                    || !integration.validEntry(entry)) {
                    return;
                }

                event.preventDefault();

                if (!this.marked.has(entry)) this.select(entry, row);
                if (this.marked.size > 1) {
                    globalThis.fwWorkspace.menu(this);
                    return;
                }

                integration.openMenu(
                    this,
                    row,
                    event.clientX,
                    event.clientY
                );
            });


            row.addEventListener("keydown", event => {
                if (event.key === "ContextMenu"
                    || (event.shiftKey && event.key === "F10")) {
                    const integration =
                        globalThis.FileWorksArchiveExplorer;

                    if (!integration
                        || this.busy
                        || !integration.validEntry(entry)) {
                        return;
                    }

                    event.preventDefault();
                    if (!this.marked.has(entry)) this.select(entry, row);
                    if (this.marked.size > 1) {
                        globalThis.fwWorkspace.menu(this);
                        return;
                    }

                    const bounds = row.getBoundingClientRect();

                    integration.openMenu(
                        this, row, bounds.left, bounds.bottom
                    );

                    return;
                }

                if (event.key === "Enter") {
                    if (this.busy || event.repeat) {
                        event.preventDefault();
                        return;
                    }
                    if (event.altKey) {
                        if (!this.marked.has(entry)) this.select(entry, row);
                        if (!this.selected) event.preventDefault();
                        return;
                    }
                    event.preventDefault();
                    this.select(entry, row);
                    this.openSelected();
                }
            });

            fragment.append(row);
        }

        this.list.append(fragment);
    }

    showMessage(message) {
        const container = document.createElement("div");
        container.className = "empty-state";

        container.innerHTML = icon("folder");

        const text = document.createElement("p");
        text.textContent = message;

        container.append(text);
        this.list.replaceChildren(container);
    }
}

const explorerPanels = {
    primary: new ExplorerPanel("primary-panel"),
    secondary: new ExplorerPanel("secondary-panel")
};

async function initializeExplorer() {
    explorerPanels.primary.activate();

    if (!explorerInvoke) {
        Object.values(explorerPanels).forEach(panel => {
            panel.showMessage(
                fwText("File browsing is available in the desktop application.")
            );
            panel.status.textContent = fwText("Browser preview");
        });

        return;
    }

    try {
        explorerHome = await explorerInvoke("home_directory");

        const primary = explorerPanels.primary;
        let startup = null;
        let startupError = null;

        try {
            startup = await explorerInvoke("startup_location");
        } catch (error) {
            startupError = fwText(String(error));
        }

        if (startup) {
            const opened = await primary.navigate(startup.directory);

            if (opened && startup.selected_name !== null) {
                const index = primary.entries.findIndex(
                    entry => (entry.kind === "file" || startup.archive_action === "create") &&
                        entry.name === startup.selected_name
                );

                const row = primary.list.querySelectorAll(
                    ".file-row"
                )[index];

                if (index >= 0 && row) {
                    primary.select(primary.entries[index], row);
                    row.scrollIntoView({ block: "nearest" });
                    if (startup.archive_action==="browse") {
                        if (/[.](zip|7z|rar|001|z01)$/i.test(primary.selected?.name)) primary.openSelected();
                    } else if (startup.archive_action) {
                        const launch = () => ["here","folder"].includes(startup.archive_action)
                            ? globalThis.fwWorkspace.native(primary,false,[primary.selected],startup.archive_action==="here")
                            : globalThis.FileWorksArchiveExplorer.quick(
                            primary, startup.archive_action
                        );
                        if (document.readyState === "complete") launch();
                        else window.addEventListener("load", launch, { once: true });
                    }
                }
            }

            if (!opened) {
                startupError = primary.status.textContent;
                await primary.navigate(explorerHome, false);
            }
        } else {
            await primary.navigate(explorerHome);
        }

        if (startupError) {
            primary.status.textContent =
                fwText("Startup path unavailable: {}", (startupError));
        }

        if (!explorerPanels.secondary.element.hidden) {
            await explorerPanels.secondary.navigate(explorerHome);
        }
    } catch (error) {
        explorerPanels.primary.status.textContent =
            fwText("Initialization failed: {}", (error));
    }
}

byId("dual-toggle").addEventListener("click", () => {
    const secondary = explorerPanels.secondary;

    if (
        !secondary.element.hidden &&
        !secondary.current &&
        explorerHome
    ) {
        secondary.navigate(explorerHome);
    }

    if (
        secondary.element.hidden &&
        activeExplorerPanel === secondary
    ) {
        explorerPanels.primary.activate();
    }
});

document.addEventListener("fileworks:explorer-visible", () => {
    activeExplorerPanel?.refreshWorkspaceStatus();
});

initializeExplorer();
