var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";

    const archivePattern = /\.(?:zip|tar\.gz|tgz|tar|gz|gzip)$/i;

    function validEntry(entry) {
        return !!entry
            && ["file", "directory"].includes(entry.kind)
            && typeof entry.path === "string"
            && entry.path.trim().length > 0
            && !entry.path.includes("\0");
    }

    function isArchive(entry) {
        return validEntry(entry)
            && entry.kind === "file"
            && archivePattern.test(entry.path);
    }

    function actionsFor(entry, other = null) {
        if (!validEntry(entry)) return [];

        const actions = [
            {
                label: fwText("Create archive"),
                panel: "create",
                values: { sources: entry.path }
            },
            {
                label: fwText("Analyze compression"),
                panel: "advise",
                values: { sources: entry.path }
            }
        ];

        if (!isArchive(entry)) return actions;

        for (const [label, panel, field] of [
            [fwText("Extract archive"), "extract", "source"],
            [fwText("Inspect archive"), "inspect", "source"],
            [fwText("Check for risks"), "xray", "source"],
            [fwText("Create verification manifest"), "verified", "manifestSource"],
            [fwText("Simulate extraction"), "simulate", "source"]
        ]) {
            actions.push({
                label,
                panel,
                values: { [field]: entry.path }
            });
        }

        if (isArchive(other) && other.path !== entry.path) {
            actions.push({
                label: fwText("Compare with other pane"),
                panel: "diff",
                values: {
                    left: entry.path,
                    right: other.path
                }
            });
        }

        return actions;
    }

    function applyFields(body, values, confirmChange) {
        const supplied = Object.entries(values);
        const updates = [];

        for (const [key, value] of supplied) {
            const field = body.querySelector(
                `[data-archive-handoff="${key}"]`
            );

            if (!field) {
                throw new Error(fwText("Archive form is unavailable."));
            }

            updates.push([field, value]);
        }

        // Clear stale output destinations when changing inputs.
        const forms = new Set(
            updates.map(([field]) => field.closest("form"))
                .filter(Boolean)
        );

        for (const form of forms) {
            const destination = form.querySelector(
                '[data-archive-handoff="destination"]'
            );

            if (destination && destination.value && !Object.hasOwn(values, "destination")) {
                updates.push([destination, ""]);
            }
        }

        const replacing = updates.some(([field, value]) =>
            field.value && field.value !== value
        );

        if (replacing && !confirmChange()) return false;

        for (const [field, value] of updates) {
            field.value = value;
        }

        // Previous results must not appear to belong to new inputs.
        for (const form of forms) {
            const result = form.nextElementSibling;

            if (result?.classList.contains("fw-archive-result")) {
                result.replaceChildren();
            }

            const message = form.querySelector(".fw-archive-message");

            if (message) message.textContent = "";
        }

        updates[0]?.[0].focus();

        return true;
    }

    function transfer(action) {
        const studio = globalThis.FileonautArchiveStudio;
        const forms = globalThis.FileonautArchiveForms;

        if (!studio || !forms) {
            throw new Error(fwText("Archive tools are unavailable."));
        }

        if (forms.activeJob() !== null) {
            throw new Error(fwText("Finish the current archive operation first."));
        }

        const controller = studio.controller();

        if (!controller || !controller.open(action.panel)) {
            throw new Error(fwText("Unable to open archive operation."));
        }

        const view = document.getElementById("archive-studio-view");
        const body = view.querySelector(".fw-archive-panel-body");

        if (!body) {
            throw new Error(fwText("Archive panel is unavailable."));
        }

        if (!applyFields(body, action.values, () =>
            window.confirm(
                fwText("Replace the existing archive form inputs?")
            )
        )) {
            return false;
        }

        selectPage("archive-studio");

        const firstKey = Object.keys(action.values)[0];
        body.querySelector(
            `[data-archive-handoff="${firstKey}"]`
        )?.focus();

        return true;
    }

    let menu = null;
    let origin = null;

    function closeMenu(restoreFocus = false) {
        if (menu) {
            menu.remove();
            menu = null;
        }

        if (restoreFocus) origin?.focus();

        origin = null;
    }

    function external(entry) {
        return validEntry(entry) && entry.kind === "file" && /\.(7z|rar|001)$/i.test(entry.path);
    }

    async function helper(panel, create) {
        if (!panel.selected || panel.busy) return;
        try {
            await explorerInvoke("archive_helper", {path: panel.selected.path, create});
        } catch (error) {
            panel.status.textContent = String(error.message || error);
        }
    }

    function openMenu(panel, anchor, x, y) {
        closeMenu();

        if (panel.busy) return false;

        const otherPanel = Object.values(explorerPanels)
            .find(item => item !== panel && !item.element.hidden);

        const actions = actionsFor(
            panel.selected,
            otherPanel?.busy ? null : otherPanel?.selected
        );

        if (!actions.length) return false;
        actions.unshift(...(globalThis.fwWorkspace?.commands(panel) || []));
        if (navigator.platform.startsWith("Win")) {
            if (external(panel.selected) || /\.zip$/i.test(panel.selected.path)) {
                actions.unshift({ label: fwText("Browse or extract with 7-Zip"), helper: false });
            }
            actions.push({ label: fwText("Password or split archive (7-Zip)"), helper: true });
        }

        origin = anchor;

        menu = document.createElement("div");
        menu.className = "fw-explorer-archive-menu";
        menu.setAttribute("role", "group");
        menu.setAttribute("aria-label", fwText("Archive actions"));

        for (const action of actions) {
            const button = document.createElement("button");

            button.type = "button";
            button.textContent = action.label;

            button.addEventListener("click", () => {
                closeMenu();

                try {
                    if (action.run) action.run();
                    else if (Object.hasOwn(action, "helper")) helper(panel, action.helper);
                    else if (!transfer(action)) anchor.focus();
                } catch (error) {
                    panel.status.textContent =
                        fwText(String(error.message || error));

                    anchor.focus();
                }
            });

            menu.append(button);
        }

        document.body.append(menu);

        const bounds = menu.getBoundingClientRect();

        menu.style.left = `${Math.max(
            4,
            Math.min(x, window.innerWidth - bounds.width - 4)
        )}px`;

        menu.style.top = `${Math.max(
            4,
            Math.min(y, window.innerHeight - bounds.height - 4)
        )}px`;

        menu.querySelector("button")?.focus();

        return true;
    }

    function propose(paths, operation, taken = []) {
        const first = paths[0];
        const cut = Math.max(first.lastIndexOf("/"), first.lastIndexOf("\\")) + 1;
        const folder = first.slice(0, cut);
        const name = first.slice(cut);
        const creating = operation === "create";
        const gzip = !creating && !/\.tar\.gz$/i.test(name) && /\.(gz|gzip)$/i.test(name);
        const base = creating
            ? (paths.length > 1 ? fwText("Archive") : name.replace(/\.[^.]+$/, "") || name)
            : name.replace(/\.(tar\.gz|tgz|tar|zip|rar|7z|gz|gzip)$/i, "");
        const stem = !base || /^\.+$/.test(base) ? fwText("Archive") : base;
        const dot = gzip ? stem.lastIndexOf(".") : -1;
        const suffix = creating ? ".zip" : dot > 0 ? stem.slice(dot) : "";
        const prefix = folder + (dot > 0 ? stem.slice(0, dot) : stem);
        const occupied = new Set([...paths, ...taken].map(path => path.toLowerCase()));
        let dest = prefix + suffix;
        for (let n = 2; occupied.has(dest.toLowerCase()); n++) {
            dest = prefix + " (" + n + ")" + suffix;
        }
        return dest;
    }

    function prepare(paths, operation, existing = [], folder = null) {
        if (!paths.length || paths.some(path => !path || /[\r\n\0]/.test(path))) {
            throw new Error(fwText("Unsupported file name."));
        }
        if (operation !== "create" && !archivePattern.test(paths[0])) return;
        const values = operation === "create" ? { sources: paths.join("\n") } : { source: paths[0] };
        if (operation !== "inspect") {
            const atTarget = folder ? [joinedPath(folder,paths[0].split(/[\\/]/).at(-1))] : paths;
            values.destination = propose(atTarget, operation, existing);
        }
        if (!transfer({ panel: operation, values })) return;
        const form = document.querySelector("#archive-studio-view .fw-archive-panel-body form");
        if (operation === "create") {
            const [format, compression] = form.querySelectorAll("select");
            format.value = "zip";
            format.dispatchEvent(new Event("change"));
            compression.value = paths.every(path => /\.(jpe?g|png|mp4|zip|7z|rar|webp|mp3)$/i.test(path))
                ? "store" : "balanced";
        }
        if (operation === "inspect") {
            form.querySelector("select").value = "inspect";
            form.requestSubmit();
        } else {
            form.querySelector('[type="submit"]').focus();
        }
    }

    function quick(panel, operation) {
        if (panel.busy) return;
        try {
            prepare([...panel.marked].map(item => item.path), operation,
                panel.entries.map(item => item.path).filter(Boolean));
        } catch (error) {
            panel.status.textContent = String(error.message || error);
        }
    }

    function shortcuts(panel, control) {
        const button = (label, action) => {
            const item = document.createElement("button");
            item.type = "button";
            item.textContent = label;
            item.addEventListener("click", action);
            control.before(item);
            return item;
        };
        const zip = button("ZIP", () => quick(panel, "create"));
        zip.title = fwText("Create ZIP");
        const extract = button(fwText("Extract"), () => /\.(7z|rar)$/i.test(panel.selected?.path)
            ? globalThis.fwWorkspace.native(panel,false) : quick(panel, "extract"));
        const star = button("", () => {
            const paths = favorites().filter(path => path !== panel.current);
            if (!favorites().includes(panel.current)) paths.unshift(panel.current);
            savePreference("fw.folders", JSON.stringify(paths.slice(0, 20)));
            document.dispatchEvent(new Event("fileworks:selection"));
        });
        star.className="favorite-folder";
        star.innerHTML=icon("star");
        zip.className="quick-zip";
        extract.className="quick-extract";
        star.title = fwText("Favorite folder");
        star.setAttribute("aria-label", star.title);
        const folders = document.createElement("select");
        folders.setAttribute("aria-label", fwText("Favorite folders"));
        folders.addEventListener("change", () => {
            const path = folders.value;
            folders.selectedIndex = 0;
            if (path) panel.navigate(path);
        });
        star.after(folders);
        function favorites() {
            try {
                const paths = JSON.parse(readPreference("fw.folders", "[]"));
                return paths.filter(path => typeof path === "string");
            } catch { return []; }
        }
        function refresh() {
            zip.disabled = !explorerInvoke || panel.busy || !panel.marked.size ||
                ![...panel.marked].every(validEntry);
            extract.hidden = !isArchive(panel.selected) && !/\.(7z|rar)$/i.test(panel.selected?.path);
            extract.disabled = panel.busy;
            star.disabled = panel.busy || !panel.current;
            const paths = favorites();
            star.setAttribute("aria-pressed",String(paths.includes(panel.current)));
            folders.hidden = !paths.length;
            folders.disabled = panel.busy;
            if (folders.dataset.paths !== JSON.stringify(paths)) {
                folders.dataset.paths = JSON.stringify(paths);
                folders.replaceChildren(new Option(fwText("Favorites"), ""),
                    ...paths.map(path => new Option(path, path)));
            }
        }
        document.addEventListener("fileworks:selection", refresh);
        refresh();
        panel.element.addEventListener("keydown", event => {
            if (event.target.closest("input, textarea, select") || panel.busy || event.defaultPrevented) return;
            if (event.ctrlKey && event.key.toLowerCase() === "a" && panel.entries.length) {
                panel.anchor = panel.entries[0];
                panel.select(panel.entries.at(-1), null, { shiftKey: true });
            } else if (event.key === "F2" && panel.selected) {
                document.querySelector('[data-file-operation="rename"]').click();
            } else if (event.key === "F5") panel.button("refresh").click();
            else if (event.altKey && event.key === "ArrowUp") panel.button("up").click();
            else return;
            event.preventDefault();
        });
    }

    function initialize() {
        const webview = window.__TAURI__?.webview?.getCurrentWebview?.();
        webview?.onDragDropEvent(({ payload }) => {
            if (payload.type !== "drop" || !payload.paths?.length ||
                document.querySelector("dialog[open]") || byId("explorer-view").hidden) return;
            try {
                const pos = payload.position;
                const hovered = pos && document.elementFromPoint(pos.x/window.devicePixelRatio,pos.y/window.devicePixelRatio);
                const target = hovered && typeof explorerPanels !== "undefined"
                    ? Object.values(explorerPanels).find(p=>p.element.contains(hovered)) : null;
                const panel = target || activeExplorerPanel;
                if (!panel || panel.busy || !panel.current) return;
                if (target) target.activate();
                const paths = payload.paths;
                const dock=hovered?.closest(".toolbar.actions button");
                if(dock){
                    globalThis.fwWorkspace.nativeDockDrop(paths,panel,dock);
                    return;
                }
                if (paths.length === 1 && /\.(7z|rar)$/i.test(paths[0])) {
                    globalThis.fwWorkspace.native(panel,false,[{path:paths[0]}],false,target?.current);
                    return;
                }
                if(paths.length===1 && archivePattern.test(paths[0])) {
                    prepare(paths,"extract",(panel.allEntries||[]).map(e=>e.path).filter(Boolean),target?.current);
                }
                else globalThis.fwWorkspace.drop(paths,panel);
            } catch (error) {
                activeExplorerPanel.status.textContent = String(error.message || error);
            }
        }).catch(error => console.warn("File drop unavailable", error));
        for (const panel of Object.values(explorerPanels)) {
            const control = document.createElement("button");

            control.type = "button";
            control.textContent = fwText("Archive actions");
            control.className = "fw-explorer-archive-action";

            panel.button("open").after(control);
            shortcuts(panel, control);

            function refresh() {
                control.disabled =
                    !explorerInvoke
                    || panel.busy
                    || !validEntry(panel.selected);
            }

            control.addEventListener("click", () => {
                const bounds = control.getBoundingClientRect();

                openMenu(
                    panel, control, bounds.left, bounds.bottom
                );
            });

            document.addEventListener(
                "fileworks:selection", refresh
            );

            refresh();
        }

        document.addEventListener("pointerdown", event => {
            if (menu && !menu.contains(event.target)) {
                closeMenu();
            }
        });

        document.addEventListener("focusin", event => {
            if (menu && !menu.contains(event.target)) {
                closeMenu();
            }
        });

        document.addEventListener("keydown", event => {
            if (!menu) return;

            if (event.key === "Escape") {
                event.preventDefault();
                closeMenu(true);
                return;
            }

            const buttons = [...menu.querySelectorAll("button")];
            const index = buttons.indexOf(document.activeElement);

            let next;

            switch (event.key) {
                case "ArrowDown":
                    next = (index + 1) % buttons.length;
                    break;
                case "ArrowUp":
                    next = (index - 1 + buttons.length) % buttons.length;
                    break;
                case "Home":
                    next = 0;
                    break;
                case "End":
                    next = buttons.length - 1;
                    break;
                default:
                    return;
            }

            event.preventDefault();
            buttons[next]?.focus();
        });

        window.addEventListener("resize", () => closeMenu());
        window.addEventListener("blur", () => closeMenu());

        document.getElementById("navigation")
            .addEventListener("click", () => closeMenu());
    }

    globalThis.FileonautArchiveExplorer = Object.freeze({
        validEntry,
        isArchive,
        external,
        helper,
        actionsFor,
        propose,
        quick,
        applyFields,
        openMenu,
        closeMenu
    });

    if (typeof document !== "undefined") {
        initialize();
    }
})();
