(() => {
    "use strict";

    const dialog = globalThis.__TAURI__?.dialog;
    const controls = [];

    let pending = false;

    function fileName(path) {
        const windows = /^[A-Za-z]:[\\/]|^\\\\/.test(path);

        return path.split(windows ? /[\\/]/ : "/")
            .filter(Boolean).at(-1) || "";
    }

    function joinPath(directory, name) {
        const windows = /^[A-Za-z]:[\\/]|^\\\\/.test(directory);
        const separator = windows ? "\\" : "/";

        return directory.endsWith(separator)
            ? directory + name
            : directory + separator + name;
    }

    function sync() {
        for (const control of controls) {
            control.button.disabled =
                pending ||
                !control.available() ||
                !control.allowed();
        }
    }

    function attach(input, config) {
        if (!input) {
            throw new Error(fwText("Missing picker field: {}", (config.id)));
        }

        const button = document.createElement("button");
        button.type = "button";
        button.textContent = config.label;
        button.dataset.pathPicker = config.id;
        button.className = "path-picker";
        button.setAttribute("aria-label", config.accessibleLabel);

        const status = document.createElement("span");
        status.className = "fw-picker-status";
        status.setAttribute("role", "status");
        status.hidden = true;

        let row = input.closest(".tool-input-row, .path-form, .fw-picker-row");

        if (!row) {
            row = document.createElement("div");
            row.className = "fw-picker-row";

            input.before(row);
            row.append(input);
        }

        input.before(button);
        row.after(status);

        const available = () => Boolean(
            config.mode === "save"
                ? dialog?.save
                : dialog?.open
        );

        const allowed = () =>
            !input.disabled &&
            !input.readOnly &&
            (config.allowed?.() ?? true);

        controls.push({ button, available, allowed });

        if (!available()) {
            button.title =
                fwText("Available in the desktop application.");
        }

        button.addEventListener("click", async () => {
            if (pending || !available() || !allowed()) return;

            const previousValue = input.value;
            const context = config.context?.();

            pending = true;
            status.hidden = true;
            status.textContent = "";
            sync();

            try {
                const options = {
                    title: config.accessibleLabel
                };

                if (config.mode === "save") {
                    if (previousValue) {
                        options.defaultPath = previousValue;
                    }
                } else {
                    options.multiple = false;
                    options.directory = config.mode === "directory";
                }

                const selected = config.mode === "save"
                    ? await dialog.save(options)
                    : await dialog.open(options);

                // Cancelling a dialog must preserve existing input.
                if (selected === null) return;

                if (typeof selected !== "string" || !selected) {
                    throw new Error(fwText("Invalid path selection."));
                }

                // Ignore results belonging to an older form or operation.
                if (!allowed() ||
                    input.value !== previousValue ||
                    config.context?.() !== context) {
                    return;
                }

                if (config.apply) {
                    await config.apply(selected);
                } else {
                    input.value = selected;

                    input.dispatchEvent(
                        new Event("input", { bubbles: true })
                    );

                    input.dispatchEvent(
                        new Event("change", { bubbles: true })
                    );
                }
            } catch (error) {
                status.textContent =
                    fwText("Unable to select path: {}", (error.message || error));

                status.hidden = false;
            } finally {
                pending = false;
                sync();
            }
        });

        new MutationObserver(sync).observe(input, {
            attributes: true,
            attributeFilter: ["disabled", "readonly"]
        });
    }

    const fields = [
        ["hash-path", "file", fwText("Browse"), fwText("Choose file to hash")],
        ["compare-first", "file", fwText("Browse"), fwText("Choose first file")],
        ["compare-second", "file", fwText("Browse"), fwText("Choose second file")],
        ["duplicates-root", "directory", fwText("Choose folder"), fwText("Choose scan directory")],
        ["copy-backup-path", "save", fwText("Browse"), fwText("Choose new backup path")],
        ["recovery-target", "save", fwText("Browse"), fwText("Choose new recovery path")]
    ];

    for (const [id, mode, label, accessibleLabel] of fields) {
        attach(document.getElementById(id), {
            id,
            mode,
            label,
            accessibleLabel,

            allowed: () => {
                if (id === "copy-backup-path") {
                    return operationDialog.open &&
                        !byId("copy-backup-area").hidden;
                }

                if (id === "recovery-target") {
                    return !byId("recovery-target-area").hidden &&
                        !window.fileonautRecoveryRunning;
                }

                return true;
            },

            context: () => {
                if (id === "copy-backup-path") {
                    return operationRequest;
                }

                if (id === "recovery-target") {
                    return [
                        byId("recovery-id").value,
                        byId("recovery-action").value
                    ].join("\n");
                }

                return activePage;
            }
        });
    }

    const historySearch = byId("history-search");
    for (const [id, mode, label] of [
        ["history-file", "file", fwText("Browse file")],
        ["history-folder", "directory", fwText("Browse folder")]
    ]) {
        attach(historySearch, {
            id,
            mode,
            label,
            accessibleLabel: fwText("Browse history by {}", fwText(mode === "file" ? "file" : "folder")),
            context: () => activePage,
            apply: selected => filterHistoryByPath(selected, mode === "directory")
        });
    }

    for (const [name, panel] of Object.entries(explorerPanels)) {
        attach(panel.input, {
            id: `explorer-${name}`,
            mode: "directory",
            label: fwText("Choose folder"),
            accessibleLabel: fwText("Choose {} directory", fwText(name)),

            allowed: () => !panel.busy && !panel.element.hidden,

            context: () => panel.current,

            async apply(selected) {
                await panel.navigate(selected);
            }
        });
    }

    const destination = byId("operation-destination");

    attach(destination, {
        id: "operation-destination",
        mode: "directory",
        label: fwText("Choose folder"),
        accessibleLabel: fwText("Choose destination folder"),

        allowed: () =>
            operationDialog.open &&
            Boolean(operationRequest?.source) &&
            ["copy", "move"].includes(operationRequest.action),

        context: () => operationRequest,

        apply(directory) {
            const name = fileName(operationRequest.source);

            if (!name) {
                throw new Error(fwText("Invalid source name."));
            }

            destination.value = joinPath(directory, name);

            destination.dispatchEvent(
                new Event("input", { bubbles: true })
            );
        }
    });

    new MutationObserver(sync).observe(operationDialog, {
        attributes: true,
        attributeFilter: ["open"]
    });

    for (const id of [
        "copy-backup-area",
        "recovery-target-area",
        "secondary-panel"
    ]) {
        new MutationObserver(sync).observe(byId(id), {
            attributes: true,
            attributeFilter: ["hidden"]
        });
    }

    document.addEventListener("fileworks:selection", sync);
    document.addEventListener("fileworks:operation-state", sync);
    document.addEventListener("change", sync);

    sync();
})();
