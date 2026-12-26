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
            [fwText("Run X-Ray"), "xray", "source"],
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

            if (destination && destination.value) {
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
        const studio = globalThis.FileWorksArchiveStudio;
        const forms = globalThis.FileWorksArchiveForms;

        if (!studio || !forms) {
            throw new Error(fwText("Archive Studio is unavailable."));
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
                    if (!transfer(action)) anchor.focus();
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

    function initialize() {
        for (const panel of Object.values(explorerPanels)) {
            const control = document.createElement("button");

            control.type = "button";
            control.textContent = fwText("Archive actions");
            control.className = "fw-explorer-archive-action";

            panel.button("open").after(control);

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

    globalThis.FileWorksArchiveExplorer = Object.freeze({
        validEntry,
        isArchive,
        actionsFor,
        applyFields,
        openMenu,
        closeMenu
    });

    if (typeof document !== "undefined") {
        initialize();
    }
})();
