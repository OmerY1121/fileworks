var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";

    const groups = [
        [fwText("Analyze"), [
            ["disk", fwText("Disk Analyzer"), "storage", fwText("Explore volumes, folders and file sizes.")],
            ["treemap", fwText("Interactive Treemap"), "columns", fwText("Visualize how files and folders use space.")],
            ["health", fwText("Storage Health"), "storage", fwText("Review capacity, known redundancy and recommendations.")]
        ]],
        [fwText("Find and understand"), [
            ["duplicates", fwText("Duplicate Manager"), "copy", fwText("Review independent copies of identical files.")],
            ["photos", fwText("Similar Photos"), "files", fwText("Compare visually similar photos.")],
            ["passport", fwText("File Passport"), "history", fwText("Track file identity and changes.")],
            ["family", fwText("Family & Guardian"), "files", fwText("Explore file relationships and last-copy protection.")]
        ]],
        [fwText("Clean up and recover"), [
            ["cleanup", fwText("Cleanup Simulator"), "queue", fwText("Review a cleanup plan before moving any files.")],
            ["recovery", fwText("Recovery Center"), "recovery", fwText("Restore files moved to the recovery vault.")]
        ]]
    ];
    const features = groups.flatMap(([, items]) => items);
    const renderers = new Map();
    let mountedController = null;

    function registerPanel(id, renderer) {
        if (!features.some(feature => feature[0] === id)) {
            throw new Error(fwText("Unknown storage panel"));
        }
        if (typeof renderer !== "function") {
            throw new TypeError(fwText("Invalid storage panel renderer"));
        }
        if (renderers.has(id)) {
            throw new Error(fwText("Storage panel already registered"));
        }
        renderers.set(id, renderer);
    }

    function element(tag, className, text) {
        const node = document.createElement(tag);
        if (className) node.className = className;
        if (text !== undefined) node.textContent = text;
        return node;
    }

    function button(className, text, action) {
        const node = element("button", className, text);
        node.type = "button";
        node.addEventListener("click", action);
        return node;
    }

    function mount(root) {
        if (!(root instanceof HTMLElement)) {
            throw new TypeError(fwText("Invalid Storage Studio root"));
        }
        const shell = element("div", "fw-storage-studio");
        const overview = element("div", "fw-storage-overview");
        const intro = element("header", "fw-storage-intro");
        intro.append(
            element("h2", "", fwText("Understand your storage")),
            element("p", "", fwText("Analyze local storage, review duplicate files and plan safe cleanup. Your files stay on your device."))
        );
        overview.append(intro);

        const panel = element("section", "fw-storage-panel");
        panel.setAttribute("aria-labelledby", "fw-storage-panel-heading");
        const panelHeader = element("header", "fw-storage-panel-header");
        const heading = element("h2", "fw-storage-panel-title");
        heading.tabIndex = -1;
        heading.id = "fw-storage-panel-heading";
        const body = element("div", "fw-storage-panel-body");
        const cards = new Map();
        let active = null;
        let dispose = null;
        let suspended = false;

        function clearPanel() {
            const previousDispose = dispose;
            dispose = null;
            try {
                if (previousDispose) previousDispose();
            } catch {
                // Navigation must remain usable if a panel fails to dispose.
            } finally {
                body.replaceChildren();
            }
        }

        function showHome() {
            const previous = active;
            clearPanel();
            active = null;
            panel.hidden = true;
            overview.hidden = false;
            if (previous !== null && !suspended) cards.get(previous)?.focus();
        }

        function open(id) {
            if (suspended) return false;
            const feature = features.find(item => item[0] === id);
            if (!feature) return false;
            if (active === id) return true;
            clearPanel();
            active = id;
            heading.textContent = feature[1];
            overview.hidden = true;
            panel.hidden = false;
            const renderer = renderers.get(id);
            if (renderer) {
                try {
                    const result = renderer(body);
                    if (typeof result === "function") dispose = result;
                } catch {
                    body.replaceChildren(element("p", "fw-storage-notice", fwText("This panel could not be opened.")));
                }
            } else {
                const notice = element("div", "fw-storage-notice");
                notice.append(
                    element("strong", "", fwText("Interface not connected yet")),
                    element("p", "", feature[3] + fwText(" This panel will be connected in a later development step. No operation has been started."))
                );
                body.append(notice);
            }
            heading.focus();
            return true;
        }

        for (const [title, items] of groups) {
            const section = element("section", "fw-storage-group");
            section.append(element("h3", "", title));
            const grid = element("div", "fw-storage-grid");
            for (const [id, name, symbol, description] of items) {
                const card = button("fw-storage-card", "", () => open(id));
                card.dataset.storagePanel = id;
                card.setAttribute("aria-label", name);
                const glyph = element("span", "fw-storage-glyph");
                // The icon markup comes exclusively from the static app icon table.
                glyph.innerHTML = icon(symbol);
                const text = element("span", "fw-storage-card-text");
                text.append(element("strong", "", name), element("small", "", description));
                card.append(glyph, text);
                cards.set(id, card);
                grid.append(card);
            }
            section.append(grid);
            overview.append(section);
        }
        panelHeader.append(button("fw-storage-back", fwText("Back to overview"), showHome), heading);
        panel.append(panelHeader, body);
        shell.append(overview, panel, element("footer", "fw-storage-footer", fwText("Local processing · Review before cleanup · No automatic deletion")));
        root.replaceChildren(shell);
        showHome();
        function suspend() {
            if (suspended) return;
            suspended = true;
            clearPanel();
        }
        function resume() {
            if (!suspended) return;
            suspended = false;
            const previous = active;
            active = null;
            if (previous !== null) open(previous);
        }
        mountedController = Object.freeze({ open, showHome, suspend, resume, activePanel: () => active });
        return mountedController;
    }

    globalThis.FileWorksStorageStudio = Object.freeze({
        mount,
        registerPanel,
        controller: () => mountedController,
        panelIds: () => features.map(item => item[0])
    });

    if (typeof document !== "undefined") {
        const root = document.getElementById("storage-studio-view");
        if (root) mount(root);
    }
})();
