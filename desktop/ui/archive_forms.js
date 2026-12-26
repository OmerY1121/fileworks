var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";

    const studio = globalThis.FileWorksArchiveStudio;

    let activeJob = null;
    let monitor = null;

    function element(tag, className, text) {
        const node = document.createElement(tag);

        if (className) node.className = className;
        if (text !== undefined) node.textContent = String(text);

        return node;
    }

    function button(text, action) {
        const node = element("button", "fw-archive-action", text);

        node.type = "button";
        node.addEventListener("click", action);

        return node;
    }

    function requiredPath(value, label) {
        if (typeof value !== "string" || !value.trim()) {
            throw new Error(fwText("{} is required.", (label)));
        }

        if (value.includes("\0")) {
            throw new Error(fwText("Invalid {}.", (label)));
        }

        return value;
    }

    function sourcePaths(value) {
        const paths = String(value ?? "")
            .split(/\r?\n/)
            .filter(path => path.trim().length > 0);

        const unique = [...new Set(paths)];

        if (!unique.length) {
            throw new Error(fwText("Select at least one source."));
        }

        return unique.map(path => requiredPath(path, fwText("Source")));
    }

    function buildRequest(operation, values) {
        switch (operation) {
            case "create": {
                const sources = sourcePaths(values.sources);

                const formats = ["zip", "tar", "tar_gz", "gzip"];
                const levels = ["store", "fast", "balanced", "maximum"];

                if (!formats.includes(values.format)) {
                    throw new Error(fwText("Invalid archive format."));
                }

                if (!levels.includes(values.compression)) {
                    throw new Error(fwText("Invalid compression level."));
                }

                if (values.format === "gzip" && sources.length !== 1) {
                    throw new Error(fwText("GZIP requires one source file."));
                }

                return {
                    operation,
                    sources,
                    destination: requiredPath(
                        values.destination, fwText("Destination")
                    ),
                    format: values.format,
                    compression: values.format === "tar"
                        ? "store"
                        : values.compression
                };
            }

            case "extract":
                return {
                    operation,
                    source: requiredPath(values.source, fwText("Archive")),
                    destination: requiredPath(
                        values.destination, fwText("Destination")
                    )
                };

            case "inspect": {
                const mode = values.mode ?? "inspect";

                if (!["inspect", "verify", "hash"].includes(mode)) {
                    throw new Error(fwText("Invalid inspection mode."));
                }

                return {
                    operation: mode,
                    source: requiredPath(values.source, fwText("Archive"))
                };
            }

            case "xray":
                return {
                    operation,
                    source: requiredPath(values.source, fwText("Archive")),
                    verify: values.verify === true
                };


            case "diff":
                return {
                    operation,
                    left: requiredPath(values.left, fwText("Left archive")),
                    right: requiredPath(values.right, fwText("Right archive")),
                    deep: values.deep === true
                };

            case "manifest_create":
                return {
                    operation,
                    source: requiredPath(values.source, fwText("Archive")),
                    destination: values.destination?.trim()
                        ? requiredPath(values.destination, fwText("Destination"))
                        : null
                };

            case "manifest_verify":
                return {
                    operation,
                    source: requiredPath(values.source, fwText("Archive")),
                    manifest: requiredPath(values.manifest, fwText("Manifest"))
                };

            case "simulate":
                return {
                    operation,
                    source: requiredPath(values.source, fwText("Archive")),
                    destination: requiredPath(
                        values.destination, fwText("Destination")
                    )
                };

            case "advise": {
                const goals = [
                    "compatibility",
                    "speed",
                    "smallest_size",
                    "unix_compatibility"
                ];

                if (!goals.includes(values.goal)) {
                    throw new Error(fwText("Invalid compression goal."));
                }

                return {
                    operation,
                    sources: sourcePaths(values.sources),
                    goal: values.goal
                };
            }

            default:
                throw new Error(fwText("Unknown archive operation."));
        }
    }

    async function backend(command, args) {
        const core = globalThis.__TAURI__?.core;

        if (typeof core?.invoke === "function") {
            return core.invoke(command, args);
        }

        throw new Error(fwText("FileWorks desktop backend is unavailable."));
    }

    async function execute(request) {
        if (activeJob !== null) {
            throw new Error(
                fwText("Another Archive Studio operation is running.")
            );
        }

        const jobId = globalThis.crypto.randomUUID();

        activeJob = jobId;

        let finalProgress = null;
        let failure = null;

        try {
            monitor?.start(jobId, request.operation);

            const queue = globalThis.FileWorksArchiveQueue;

            if (!queue
                && typeof document !== "undefined"
                && document.getElementById?.("queue-list")) {
                throw new Error(fwText("Archive operation queue is unavailable."));
            }

            const response = queue
                ? await queue.enqueue(jobId, request)
                : await backend(
                    "archive_studio_run",
                    { jobId, request }
                );

            if (!response || response.job_id !== jobId) {
                throw new Error(fwText("Invalid archive backend response."));
            }

            finalProgress = response.progress || null;

            if (response.ok !== true) {
                if (finalProgress?.status === "cancelled") {
                    throw new Error(fwText("Operation cancelled."));
                }

                const error = response.error || fwText("Archive operation failed.");

                throw new Error(response.history_warning
                    ? fwText("{}\\nHistory warning: {}", (error), (response.history_warning))
                    : error
                );
            }

            return {
                ...response.data,
                history_id: response.history_id ?? null,
                history_warning: response.history_warning ?? null
            };
        } catch (error) {
            failure = error;
            throw error;
        } finally {
            activeJob = null;

            monitor?.finish(
                jobId,
                finalProgress,
                failure
            );
        }
    }

    let pathFieldId = 0;

    function pathField(label, options = {}) {
        const heading = element("label", "fw-archive-label", label);

        const input = element(
            options.multiple ? "textarea" : "input",
            "fw-archive-input"
        );

        if (!options.multiple) input.type = "text";

        input.id = `archive-path-${++pathFieldId}`;
        heading.htmlFor = input.id;
        input.placeholder = options.placeholder || "";

        const row = element("div", "fw-archive-field-group");
        const controls = element("div", "fw-picker-row fw-archive-path");
        row.append(heading, controls);

        const dialog = globalThis.__TAURI__?.dialog;

        function applySelection(selection) {
            if (selection === null || selection === undefined) {
                return;
            }

            const paths = Array.isArray(selection)
                ? selection
                : [selection];

            if (!paths.every(path => typeof path === "string")) {
                throw new Error(fwText("Invalid file selection."));
            }

            if (options.multiple) {
                input.value = [
                    ...input.value.split(/\r?\n/).filter(Boolean),
                    ...paths
                ].filter((path, index, all) => {
                    return all.indexOf(path) === index;
                }).join("\n");
            } else {
                input.value = paths[0] || "";
            }
        }

        if (options.picker) {
            const pickerError = element(
                "p", "fw-archive-message"
            );
            pickerError.setAttribute("role", "status");
            const pickerControls = [];
            let selecting = false;

            function pickerButton(title, available, choose, apply = applySelection) {
                const control = button(title, async () => {
                    if (selecting || !available) return;
                    const oldValue = input.value;
                    selecting = true;
                    pickerControls.forEach(picker => { picker.node.disabled = true; });
                    pickerError.textContent = "";

                    try {
                        const selection = await choose();
                        if (input.isConnected && input.value === oldValue) apply(selection);
                    } catch (error) {
                        pickerError.textContent = String(
                            error.message || error
                        );
                    } finally {
                        selecting = false;
                        pickerControls.forEach(picker => { picker.node.disabled = !picker.available; });
                    }
                });
                control.className += " path-picker";
                control.disabled = !available;
                if (!available) control.title = fwText("Available in the desktop application.");
                pickerControls.push({ node: control, available });
                controls.append(control);
            }

            if (options.picker === "save") {
                pickerButton(fwText("Browse"), dialog?.save, () => dialog.save({
                    title: label,
                    ...(input.value ? { defaultPath: input.value } : {})
                }));
            }

            if (options.picker === "open") {
                pickerButton(
                    options.multiple ? fwText("Add files") : fwText("Browse"),
                    dialog?.open,
                    () => dialog.open({
                        title: label,
                        multiple: !!options.multiple,
                        directory: false
                    })
                );

                if (options.multiple) {
                    pickerButton(fwText("Add folder"), dialog?.open, () => dialog.open({
                        title: label,
                        multiple: false,
                        directory: true
                    }));
                }
            }


            if (options.picker === "destination") {
                pickerButton(fwText("Choose parent folder"), dialog?.open,
                    () => dialog.open({ multiple: false, directory: true, title: label }),
                    selected => {
                        if (selected === null) return;
                        if (typeof selected !== "string" || !selected) {
                            throw new Error(fwText("Invalid folder selection."));
                        }
                        const separator = /^[A-Za-z]:[\\/]|^\\\\/.test(selected) ? "\\" : "/";
                        input.value = selected.endsWith(separator) ? selected : selected + separator;
                        input.focus();
                        pickerError.textContent = fwText("Enter a new output name after the selected path.");
                    });
            }

            row.append(pickerError);
        }

        controls.append(input);
        return { row, input };
    }

    function selectField(label, choices, initial) {
        const wrapper = element("label", "fw-archive-field");
        const input = element("select", "fw-archive-input");

        wrapper.append(
            element("span", "fw-archive-label", label),
            input
        );

        for (const [value, text] of choices) {
            const option = element("option", "", text);

            option.value = value;
            input.append(option);
        }

        input.value = initial;

        return { row: wrapper, input };
    }

    function checkboxField(label) {
        const row = element("label", "fw-archive-checkbox");
        const input = element("input");

        input.type = "checkbox";

        row.append(input, element("span", "", label));

        return { row, input };
    }

    function bytes(value) {
        if (value === null || value === undefined) return "—";

        if (!Number.isFinite(value) || value < 0) return "—";

        const units = ["B", "KiB", "MiB", "GiB", "TiB"];

        let amount = value;
        let unit = 0;

        while (amount >= 1024 && unit < units.length - 1) {
            amount /= 1024;
            unit++;
        }

        return `${amount.toFixed(unit === 0 ? 0 : 2)} ${units[unit]}`;
    }

    function summary(root, items) {
        const grid = element("dl", "fw-archive-summary");

        for (const [label, value] of items) {
            const item = element("div", "fw-archive-summary-item");

            item.append(
                element("dt", "fw-archive-muted", label),
                element("dd", "", value ?? "—")
            );

            grid.append(item);
        }

        root.append(grid);
    }

    function table(root, headers, rows, renderRow) {
        const wrapper = element("div", "fw-archive-table-wrap");
        const controls = element("div", "fw-archive-actions");
        const grid = element("table", "fw-archive-table");

        const head = element("thead");
        const heading = element("tr");

        for (const title of headers) {
            const cell = element("th", "", title);
            cell.scope = "col";
            heading.append(cell);
        }

        head.append(heading);

        const body = element("tbody");
        const status = element("span", "fw-archive-muted");

        const pageSize = 100;

        let page = 0;

        const previous = button(fwText("Previous"), () => {
            page--;
            render();
        });

        const next = button(fwText("Next"), () => {
            page++;
            render();
        });

        function render() {
            const start = page * pageSize;
            const end = Math.min(start + pageSize, rows.length);

            body.replaceChildren();

            for (const row of rows.slice(start, end)) {
                const tr = element("tr");

                for (const value of renderRow(row)) {
                    tr.append(element("td", "", value ?? "—"));
                }

                body.append(tr);
            }

            previous.disabled = page === 0;
            next.disabled = end >= rows.length;

            status.textContent = rows.length
                ? fwText("{}–{} of {}", (start + 1), (end), (rows.length))
                : fwText("No entries");
        }

        grid.append(head, body);
        wrapper.append(grid);

        controls.append(previous, status, next);

        root.append(wrapper, controls);

        render();
    }

    function mountForm(root, config) {
        const form = element("form", "fw-archive-form");
        const result = element("section", "fw-archive-result");
        const message = element("p", "fw-archive-message");

        message.setAttribute("role", "status");
        message.setAttribute("aria-live", "polite");

        const submit = element(
            "button",
            "fw-archive-primary",
            config.submit
        );

        submit.type = "submit";

        for (const field of config.fields) {
            form.append(field.row);
        }

        form.append(submit, message);

        form.addEventListener("submit", async event => {
            event.preventDefault();

            if (submit.disabled) return;

            submit.disabled = true;
            result.replaceChildren();
            message.textContent = fwText("Running...");

            try {
                const request = config.request();
                const data = await execute(request);

                config.render(result, data);

                message.textContent = data.history_warning
                    ? fwText("Operation completed. History warning: {}", (data.history_warning))
                    : fwText("Operation completed.");
            } catch (error) {
                message.textContent = fwText(String(error.message || error));
            } finally {
                submit.disabled = false;
            }
        });

        root.append(form, result);

        return { form, result, message };
    }

    globalThis.FileWorksArchiveForms = Object.freeze({
        element,
        button,
        pathField,
        selectField,
        checkboxField,
        summary,
        table,
        bytes,
        mountForm,
        buildRequest,
        sourcePaths,
        requiredPath,
        backend,
        execute,
        activeJob: () => activeJob,
        registerPanel: studio.registerPanel
    });

    if (typeof document !== "undefined") {
        const view = document.getElementById?.(
            "archive-studio-view"
        );

        const shell = view?.querySelector?.(
            ".fw-archive-studio"
        );

        if (shell && globalThis.FileWorksArchiveProgress) {
            monitor = globalThis.FileWorksArchiveProgress.mount(
                shell,
                globalThis.FileWorksArchiveForms
            );
        }
    }
})();
