"use strict";

(() => {
    const get = id => document.getElementById(`fileflow-${id}`);
    const limit = 1024 * 1024;
    const definitions = {
        trigger: {
            manual: [fwText("Manual")],
            file_created: [fwText("File created"), ["folder", fwText("Watch folder")]],
            file_modified: [fwText("File modified"), ["folder", fwText("Watch folder")]],
            usb_connected: [fwText("USB connected"), ["volume_label", fwText("Volume label")]],
            interval: [fwText("Interval"), ["seconds", fwText("Seconds"), 1, 4294967295]]
        },
        conditions: {
            extension: [fwText("Extension"), ["value", fwText("Extension without dot")]],
            name_contains: [fwText("Name contains"), ["value", fwText("Text")]],
            path_prefix: [fwText("Path prefix"), ["path", fwText("Relative path")]],
            size: [fwText("File size"), ["min_bytes", fwText("Minimum bytes"), 0], ["max_bytes", fwText("Maximum bytes"), 0]],
            modified_after: [fwText("Modified after"), ["unix_seconds", fwText("Unix timestamp in seconds"), 0]]
        },
        actions: {
            copy_original: [fwText("Copy with original name")],
            copy: [fwText("Copy"), ["destination", fwText("Relative destination")]],
            move: [fwText("Move"), ["destination", fwText("Relative destination")]],
            rename: [fwText("Rename"), ["destination", fwText("Relative destination")]],
            zip: ["ZIP", ["destination", fwText("Relative .zip destination")]],
            hash: [fwText("Hash")],
            compare: [fwText("Compare"), ["other", fwText("Relative comparison file")]],
            sync: [fwText("Preview one-way sync"), ["destination", fwText("Relative destination folder")]]
        }
    };
    let draft = { name: get("name").value, trigger: { kind: "manual" }, conditions: [], actions: [] };
    let dragged;
    let busy = false;
    let activePreview;
    let copyReviewId;
    let actionReviewId;
    let lastId = 0;

    const mode = () => get("mode").value;
    const picks = {source: null, destination: null};
    const needsFile = () => !["custom", "watch"].includes(mode());
    let reviewedSource;

    function rule() {
        if (mode() === "custom") return draft;
        const file = picks.source?.file;
        const actions = {
            copy: {kind: "copy_original"},
            watch: {kind: "copy_original"},
            zip: {kind: "zip", destination: file ? file + ".zip" : ""},
            hash: {kind: "hash"}
        };
        return {
            name: get("mode").selectedOptions[0].textContent,
            trigger: mode() === "watch" ? {kind:"file_created", folder:"."} : {kind:"manual"},
            conditions: [], actions: [actions[mode()]]
        };
    }
    function needsTarget() {
        const actions = rule().actions;
        return !actions.length || actions.some(action => action.kind !== "hash");
    }
    function updatePicks() {
        get("pick-source").textContent = needsFile() ? fwText("Choose source file") : fwText("Choose source folder");
        get("picked-source").textContent = picks.source?.path ?? fwText("Not selected");
        get("picked-destination").textContent = picks.destination?.path ?? fwText("Not selected");
        get("target-row").hidden = !needsTarget();
        const summary = get("summary");
        summary.hidden = !picks.source || !needsTarget() || !picks.destination || mode() === "custom";
        summary.textContent = "";
        if (!summary.hidden) {
            const path = picks.destination.path;
            if (mode() === "watch") {
                summary.textContent = fwText("After you start, add a file to the source folder within 60 seconds.");
                return;
            }
            const name = mode() === "zip" ? rule().actions[0].destination : picks.source.file;
            const output = path.replace(/[\\/]$/, "") + (path.includes("\\") ? "\\" : "/") + name;
            summary.textContent = mode() === "zip" ? fwText("Archive location • {}", output) : fwText("Copy to {}", output);
        }
    }
    function updateMode() {
        const custom = mode() === "custom";
        const watch = mode() === "watch";
        if (picks.source && Boolean(picks.source.file) !== needsFile()) picks.source = null;
        get("custom").hidden = !custom;
        get("hint").textContent = {
            copy: fwText("Choose a file and a folder. The copy keeps its name. Existing files are never replaced."),
            watch: fwText("Choose the folder to watch and the folder for copies. Only new files are checked. You approve each copy."),
            hash: fwText("Choose a file to see its BLAKE3 checksum."),
            zip: fwText("Choose a file and the folder for its ZIP archive."),
            custom: fwText("Choose the folders, then enter names relative to them. Use a single dot to watch the selected folder itself.")
        }[mode()];
        get("preview").hidden = watch;
        get("preview").textContent = custom ? fwText("Preview workflow")
            : mode() === "hash" ? fwText("Calculate checksum") : fwText("Preview");
        get("wait").textContent = watch ? fwText("Wait for the next file") : fwText("Wait for trigger");
        get("wait").classList.toggle("primary-button", watch);
        get("continuous").checked = false;
        updateTriggerControls();
        updatePicks();
        clearReview();
        message("");
    }
    function folderIds() {
        if (!picks.source) throw new Error(needsFile() ? fwText("Choose a source file.") : fwText("Choose a source folder."));
        if (needsTarget() && !picks.destination) throw new Error(fwText("Choose a destination folder."));
        return {source: picks.source.id, destination: needsTarget() ? picks.destination.id : null};
    }
    get("mode").addEventListener("change", updateMode);
    for (const slot of ["source", "destination"]) {
        get("pick-" + slot).addEventListener("click", () => {
            const previous = get("status").textContent;
            const role = slot === "source" && needsFile() ? "file" : slot;
            return task(async () => {
                const picked = await invoke("fileflow_pick", {role});
                if (!picked) { message(previous); return; }
                picks[slot] = picked;
                get("arm").checked = false;
                clearReview();
                updatePicks();
                message("");
            }, "");
        });
    }

    const message = text => { get("status").textContent = text; };
    function clearReview() {
        if (!busy) message("");
        get("review").replaceChildren();
        get("queue-copy").hidden = get("copy").hidden = true;
        copyReviewId = undefined;
        actionReviewId = undefined;
        get("action").hidden = true;
    }
    function invoke(command, args) {
        const core = globalThis.__TAURI__?.core;
        if (!core) throw new Error(fwText("Open the FileWorks desktop app for this action."));
        return core.invoke(command, args);
    }
    function errorText(error) { return fwText(error instanceof Error ? error.message : String(error)); }
    function element(tag, text) {
        const node = document.createElement(tag);
        if (text !== undefined) node.textContent = text;
        return node;
    }
    function button(label, onClick) {
        const node = element("button", label);
        node.type = "button";
        node.addEventListener("click", onClick);
        return node;
    }
    function specs(group, kind) {
        if (!Object.hasOwn(definitions[group], kind)) throw new Error(fwText("Unknown workflow block."));
        return definitions[group][kind];
    }
    function newBlock(group, kind) {
        const [, ...fields] = specs(group, kind);
        return { kind, ...Object.fromEntries(fields.map(([key, , min]) => [key, min ?? ""])) };
    }
    function initializeOptions(select, group) {
        for (const [kind, [title]] of Object.entries(definitions[group])) {
            const option = element("option", title);
            option.value = kind;
            select.append(option);
        }
    }
    function renderFields(group, block, container) {
        const [, ...fields] = specs(group, block.kind);
        container.replaceChildren();
        for (const [key, title, min, max = Number.MAX_SAFE_INTEGER] of fields) {
            const label = element("label", title);
            const input = element("input");
            input.value = block[key];
            input.required = true;
            if (key === "folder") input.placeholder = ".";
            if (min !== undefined) {
                input.type = "number";
                input.min = min;
                input.max = max;
                input.step = 1;
            } else {
                input.maxLength = 1024;
            }
            input.addEventListener("input", () => {
                block[key] = min === undefined ? input.value : input.valueAsNumber;
                clearReview();
            });
            label.append(input);
            container.append(label);
        }
    }
    function move(group, from, to, focus) {
        if (busy || from === to || to < 0 || to >= draft[group].length) return;
        const [block] = draft[group].splice(from, 1);
        draft[group].splice(to, 0, block);
        clearReview();
        renderList(group);
        if (focus) {
            const row = get(group).children[to];
            (row.querySelector(`button[data-move="${focus}"]:not(:disabled)`) ?? row.querySelector("button")).focus();
        }
    }
    function renderList(group) {
        if (group === "actions") updatePicks();
        const list = get(group);
        list.replaceChildren();
        draft[group].forEach((block, index) => {
            const [title] = specs(group, block.kind);
            const row = element("li");
            row.className = "fileflow-block";
            row.setAttribute("aria-label", fwText("{} block {}", (title), (index + 1)));
            const handle = element("strong", title);
            handle.draggable = true;
            handle.addEventListener("dragstart", event => {
                if (busy) { event.preventDefault(); return; }
                dragged = { group, index };
                event.dataTransfer.setData("text/plain", title);
                event.dataTransfer.effectAllowed = "move";
            });
            handle.addEventListener("dragend", () => { dragged = undefined; });
            row.addEventListener("dragover", event => {
                if (dragged?.group === group) event.preventDefault();
            });
            row.addEventListener("drop", event => {
                if (dragged?.group !== group) return;
                event.preventDefault();
                move(group, dragged.index, index);
                dragged = undefined;
            });
            const fields = element("div");
            fields.className = "fileflow-fields";
            renderFields(group, block, fields);
            const controls = element("div");
            controls.className = "fileflow-controls";
            const up = button(fwText("Move up"), () => move(group, index, index - 1, "up"));
            const down = button(fwText("Move down"), () => move(group, index, index + 1, "down"));
            up.dataset.move = "up";
            down.dataset.move = "down";
            up.disabled = index === 0;
            down.disabled = index + 1 === draft[group].length;
            const remove = button(fwText("Remove"), () => {
                draft[group].splice(index, 1);
                clearReview();
                renderList(group);
                get(`${group}-add`).focus();
            });
            controls.append(up, down, remove);
            row.append(handle, fields, controls);
            list.append(row);
        });
        get(`${group}-add`).disabled = draft[group].length >= 64;
    }
    function render() {
        get("name").value = draft.name;
        get("trigger").value = draft.trigger.kind;
        renderFields("trigger", draft.trigger, get("trigger-fields"));
        updateTriggerControls();
        renderList("conditions");
        renderList("actions");
        clearReview();
    }
    function updateTriggerControls() {
        const monitor = mode() === "custom" && draft.trigger.kind !== "manual";
        get("wait").hidden = !monitor && mode() !== "watch";
        get("monitor").hidden = get("monitor-help").hidden = !monitor;
        get("continuous-option").hidden = get("arm-option").hidden = !monitor;
        get("arm").checked = false;
    }
    function shape(object, keys) {
        if (!object || typeof object !== "object" || Array.isArray(object)
            || Object.keys(object).length !== keys.length
            || keys.some(key => !Object.hasOwn(object, key))) {
            throw new Error(fwText("The workflow contains unexpected fields."));
        }
    }
    function text(value) {
        if (typeof value !== "string" || !value.trim() || /\p{Cc}/u.test(value)
            || new TextEncoder().encode(value).length > 1024) {
            throw new Error(fwText("Fill in each text field using 1–1024 UTF-8 bytes."));
        }
    }
    function checkBlock(group, block) {
        if (typeof block?.kind !== "string") throw new Error(fwText("Missing block type."));
        const [, ...fields] = specs(group, block.kind);
        shape(block, ["kind", ...fields.map(([key]) => key)]);
        for (const [key, title, min, max = Number.MAX_SAFE_INTEGER] of fields) {
            if (min === undefined) text(block[key]);
            else if (!Number.isSafeInteger(block[key]) || block[key] < min || block[key] > max) {
                throw new Error(fwText("{} is outside the supported whole-number range.", (title)));
            }
        }
        if (block.kind === "size" && block.min_bytes > block.max_bytes) {
            throw new Error(fwText("Minimum bytes must not exceed maximum bytes."));
        }
    }
    function validate(document) {
        shape(document, ["version", "workflow"]);
        if (document.version !== 1) throw new Error(fwText("Unsupported workflow version."));
        const workflow = document.workflow;
        shape(workflow, ["name", "trigger", "conditions", "actions"]);
        text(workflow.name);
        checkBlock("trigger", workflow.trigger);
        for (const group of ["conditions", "actions"]) {
            const blocks = workflow[group];
            if (!Array.isArray(blocks) || blocks.length > 64 || (group === "actions" && !blocks.length)) {
                throw new Error(fwText("Use up to 64 conditions and 1–64 actions."));
            }
            blocks.forEach(block => checkBlock(group, block));
        }
        return workflow;
    }
    function encode(workflow = rule()) {
        const document = { version: 1, workflow };
        validate(document);
        const json = JSON.stringify(document);
        if (new TextEncoder().encode(json).length > limit) throw new Error(fwText("Workflow is too large."));
        return json;
    }
    function load(json) {
        if (new TextEncoder().encode(json).length > limit) throw new Error(fwText("Workflow is too large."));
        draft = validate(JSON.parse(json));
        get("mode").value = "custom";
        picks.source = picks.destination = null;
        get("source").value = "";
        render();
        updateMode();
    }
    async function task(work, start) {
        if (busy) return;
        busy = true;
        get("editor").disabled = get("library").disabled = true;
        message(start);
        try {
            await work();
        } catch (error) {
            message(errorText(error));
        } finally {
            busy = false;
            get("editor").disabled = get("library").disabled = !get("license").hidden;
        }
    }
    function recordArgs() {
        const id = get("record").value;
        if (!/^[a-z0-9-]{1,64}$/.test(id)) throw new Error(fwText("Use lowercase letters, digits or hyphens for the record ID."));
        return { id, template: get("template").checked };
    }
    function history(text) {
        const list = get("history");
        list.prepend(element("li", text));
        if (list.children.length > 20) list.lastElementChild.remove();
    }

    initializeOptions(get("trigger"), "trigger");
    get("trigger").addEventListener("change", () => {
        draft.trigger = newBlock("trigger", get("trigger").value);
        if ("folder" in draft.trigger) draft.trigger.folder = ".";
        renderFields("trigger", draft.trigger, get("trigger-fields"));
        updateTriggerControls();
        clearReview();
    });
    get("name").addEventListener("input", () => { draft.name = get("name").value; clearReview(); });
    get("source").addEventListener("input", clearReview);
    for (const group of ["conditions", "actions"]) {
        initializeOptions(get(`${group}-kind`), group);
        get(`${group}-add`).addEventListener("click", () => {
            draft[group].push(newBlock(group, get(`${group}-kind`).value));
            clearReview();
            renderList(group);
            const row = get(group).lastElementChild;
            (row.querySelector("input") ?? row.querySelector("button:last-child")).focus();
        });
    }
    get("save").addEventListener("click", () => task(async () => {
        await invoke("fileflow_save_definition", { ...recordArgs(), document: encode() });
        message(fwText("Saved a new local record."));
    }, fwText("Saving workflow…")));
    get("load").addEventListener("click", () => task(async () => {
        load(await invoke("fileflow_load_definition", recordArgs()));
        message(fwText("Loaded local record."));
    }, fwText("Loading workflow…")));
    get("export").addEventListener("click", () => task(async () => {
        const url = URL.createObjectURL(new Blob([encode()], { type: "application/json" }));
        const link = element("a");
        link.href = url;
        link.download = "fileworks-workflow.json";
        link.click();
        setTimeout(() => URL.revokeObjectURL(url), 1000);
        message(fwText("Exported workflow JSON."));
    }, fwText("Exporting workflow…")));
    get("import").addEventListener("change", () => {
        const file = get("import").files[0];
        get("import").value = "";
        if (!file) return;
        void task(async () => {
            if (file.size > limit) throw new Error(fwText("Workflow is too large."));
            const document = await file.text();
            validate(JSON.parse(document));
            await invoke("fileflow_validate_definition", { document });
            load(document);
            message(fwText("Imported workflow into the builder."));
        }, fwText("Importing workflow…"));
    });
    function preview(waitForTrigger) {
        return task(async () => {
            clearReview();
            const folders = folderIds();
            const workflow = rule();
            const document = encode(workflow);
            const source = needsFile() ? picks.source.file : mode() === "watch" ? "" : get("source").value;
            if (!waitForTrigger || ["interval", "usb_connected"].includes(workflow.trigger.kind)) text(source);
            lastId = Math.max(lastId + 1, Date.now());
            const request = { id: lastId, cancelled: false };
            activePreview = request;
            get("cancel").hidden = false;
            try {
                const args = { id: request.id, document, source, folders };
                if (waitForTrigger) args.waitForTrigger = true;
                const result = await invoke("fileflow_preview", args);
                if (request.cancelled) return;
                reviewedSource = result.source || source;
                if (waitForTrigger && result.source) {
                    get("review").append(element("li", result.source));
                }
                if (result.copy_review === true) {
                    copyReviewId = request.id;
                    get("queue-copy").textContent=fwText("Queue copy for approval");
                    get("queue-copy").hidden = mode() !== "custom";
                    get("copy").hidden = false;
                }
                if (result.action_review) {
                    actionReviewId = request.id;
                    get("queue-copy").textContent=fwText("Queue actions for approval");
                    get("queue-copy").hidden = mode() !== "custom";
                    get("action").hidden = false;
                    get("review").append(element("li", result.action_review));
                }
                const reviewLabels = {
                    read_only: fwText("Read only"),
                    new_output: fwText("New output"),
                    source_change: fwText("Changes source location"),
                    sync_review: fwText("Sync review")
                };
                result.steps.forEach((step, index) => {
                    const label = specs("actions", workflow.actions[index].kind)[0];
                    if (mode() !== "custom") {
                        const detail = step.detail || (step.destination_payload_bytes
                            ? fwText("{} bytes", step.destination_payload_bytes) : label);
                        get("review").append(element("li", detail));
                        return;
                    }
                    const counts = step.review === "sync_review"
                        ? fwText(", {} replacements, {} conflicts", (step.replacements), (step.conflicts)) : "";
                    get("review").append(element("li",
                        fwText("{} — {}, {} payload bytes{}", (label), (reviewLabels[step.review]), (step.destination_payload_bytes), (counts))
                        + (step.detail ? ` · ${step.detail}` : "")));
                });
                let status = fwText("Preview ready for review. No files changed.");
                if (result.validation_required) status = fwText("Preview only. Changing existing files requires the Windows validation build.");
                else if (result.skipped) status = fwText("Conditions did not match.");
                else if (mode() === "watch" && !result.copy_review) status = fwText("This file could only be previewed. Nothing was copied.");
                message(status);
                history(`${workflow.name} · ${status}`);
            } catch (error) {
                if (!request.cancelled) throw error;
            } finally {
                activePreview = undefined;
                get("cancel").hidden = true;
            }
        }, waitForTrigger
            ? fwText("Waiting up to 60 seconds for a matching event…")
            : fwText("Checking the file…"));
    }
    get("preview").addEventListener("click", () => preview(false));
    get("wait").addEventListener("click", () => preview(true));
    get("monitor").addEventListener("click", () => task(async () => {
        clearReview();
        const folders = folderIds();
        const document = encode();
        const source = get("source").value;
        if (["interval", "usb_connected"].includes(draft.trigger.kind)) text(source);
        lastId = Math.max(lastId + 1, Date.now());
        const request = { id: lastId, cancelled: false, monitor: true };
        activePreview = request;
        get("cancel").hidden = false;
        get("cancel").textContent = fwText("Stop monitoring");
        try {
            const args = { id: request.id, document, source, folders };
            if (get("continuous").checked) args.continuous = true;
            if (get("arm").checked) {
                text(source);
                args.runReviewed = true;
                get("arm").checked = false;
            }
            const entries = await invoke("fileflow_monitor", args);
            for (const entry of entries) {
                const row = `${entry.source} · ${fwText.status(entry.outcome)}`;
                get("review").append(element("li", row));
                history(row);
            }
            message(args.runReviewed ? fwText("Monitoring ended. {} recent results shown.", (entries.length)) : fwText("Monitoring ended. {} trigger previews recorded.", (entries.length)));
        } finally {
            activePreview = undefined;
            get("cancel").hidden = true;
            get("cancel").textContent = fwText("Cancel preview");
        }
    }, fwText("Monitoring for changes…")));
    function confirmAction(id, row) {
        return task(async () => {
            if (id === undefined) return;
            if (row) row.remove();
            else clearReview();
            const request = { id, action: true };
            activePreview = request;
            get("cancel").hidden=false;
            get("cancel").textContent=fwText("Stop workflow");
            try {
                const result = await invoke("fileflow_confirm_action", { id });
                message(fwText.status(result));
                history(result);
            } finally {
                activePreview=undefined;
                get("cancel").hidden=true;
                get("cancel").textContent=fwText("Cancel preview");
            }
        }, fwText("Review the action in the desktop dialog."));
    }
    get("action").addEventListener("click", () => confirmAction(actionReviewId));
    get("queue-copy").addEventListener("click", () => task(async () => {
        const action = actionReviewId !== undefined;
        const id = action ? actionReviewId : copyReviewId;
        if (id === undefined) return;
        await invoke("fileflow_queue_copy", { id });
        const row = element("li", `${rule().name} · ${reviewedSource} `);
        row.append(button(action ? fwText("Review queued actions") : fwText("Review queued copy"), () => action ? confirmAction(id, row) : confirmCopy(id, row)),
            button(fwText("Discard"), () => task(async () => {
                await invoke("fileflow_discard_queued", { id });
                row.remove();
                message(fwText("Queued review discarded."));
            }, fwText("Discarding queued review…"))));
        get("inbox").append(row);
        clearReview();
        message(action ? fwText("Actions queued for review.") : fwText("Copy queued for review."));
    }, fwText("Queuing review…")));
    get("copy").addEventListener("click", () => confirmCopy(copyReviewId));
    function confirmCopy(id, row) {
        return task(async () => {
            if (id === undefined) return;
            if (row) row.remove();
            else clearReview();
            const request = { id, cancelled: false, copy: true };
            activePreview = request;
            get("cancel").hidden = false;
            get("cancel").textContent = fwText("Cancel copy");
            try {
                const result = await invoke("fileflow_confirm_copy", { id });
                message(fwText.status(result));
                history(result);
            } finally {
                activePreview = undefined;
                get("cancel").hidden = true;
                get("cancel").textContent = fwText("Cancel preview");
            }
        }, fwText("Review the copy in the desktop dialog."));
    }
    get("cancel").addEventListener("click", async () => {
        const request = activePreview;
        if (!request || request.cancelled) return;
        request.cancelled = true;
        message(fwText("Stopping the workflow. Close any open dialogs."));
        try {
            await invoke("fileflow_cancel_preview", { id: request.id });
            if (!request.monitor && !request.copy && !request.action && (!activePreview || activePreview === request)) message(fwText("Preview cancelled."));
        } catch (error) {
            if (!activePreview || activePreview === request) message(errorText(error));
        }
    });
    render();
    updateMode();
})();
