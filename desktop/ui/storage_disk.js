var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";

    const PAGE_SIZE = 50;
    let sequence = 0;
    function jobId() {
        return `directory-${Date.now()}-${++sequence}-${Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, "0")).join("")}`;
    }

    // IPC byte counts are decimal strings, never rounded JavaScript numbers.
    function formatBytes(value) {
        if (typeof value !== "string" || !/^\d{1,39}$/.test(value)) return fwText("Unavailable");
        const bytes = BigInt(value);
        if (bytes >= (1n << 128n)) return fwText("Unavailable");
        const units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB", "ZiB", "YiB"];
        let divisor = 1n;
        let unit = 0;
        while (bytes >= divisor * 1024n && unit < units.length - 1) {
            divisor *= 1024n;
            unit++;
        }
        if (!unit) return `${bytes} B`;
        const tenths = (bytes * 10n + divisor / 2n) / divisor;
        return `${tenths / 10n}.${tenths % 10n} ${units[unit]}`;
    }

    function createSession(invoke, nextId = jobId, preferences = () => null) {
        let state = Object.freeze({ phase: "idle", report: null, jobId: null, message: "" });
        const listeners = new Set();
        function publish(next) {
            state = Object.freeze(next);
            for (const listener of listeners) listener(state);
        }
        async function scan(root) {
            if (["scanning", "cancelling", "clearing", "mutating"].includes(state.phase)) return false;
            if (typeof root !== "string" || !root.trim() || root.includes("\0")) return false;
            let policy;
            try { policy = preferences(); }
            catch (error) {
                publish({ ...state, message: fwText("Scan preferences unavailable. Review Settings: {}", (error.message || error)) });
                return false;
            }
            const id = nextId();
            publish({ phase: "scanning", report: null, jobId: id, message: fwText("Scanning directory…") });
            try {
                const report = await invoke("storage_scan_directory", policy ? { jobId: id, root, preferences: policy } : { jobId: id, root });
                if (report?.jobId !== id) throw new Error(fwText("Unexpected scan response"));
                publish({ phase: "ready", report: Object.freeze(report), jobId: id,
                    message: report.complete ? fwText("Scan completed.") : fwText("Incomplete scan: {}. Results are partial.{}", (report.completion), (report.filteredEntries ? fwText(" {} entries filtered.", (report.filteredEntries)) : "")) });
                return true;
            } catch (error) {
                publish({ phase: "idle", report: null, jobId: null, message: fwText(String(error.message || error)) });
                return false;
            }
        }
        async function cancel() {
            if (state.phase !== "scanning") return false;
            const id = state.jobId;
            publish({ ...state, phase: "cancelling", message: fwText("Requesting cancellation…") });
            try {
                const accepted = await invoke("storage_cancel_scan", { jobId: id });
                if (state.jobId === id && state.phase === "cancelling") {
                    publish({ ...state, phase: accepted ? "cancelling" : "scanning",
                        message: accepted ? fwText("Cancellation requested; waiting for scan to stop.") : fwText("Cancellation not accepted; waiting for scan result.") });
                }
                return accepted;
            } catch (error) {
                if (state.jobId === id && state.phase === "cancelling") {
                    publish({ ...state, phase: "scanning", message: fwText("Cancellation failed: {}", (error.message || error)) });
                }
                return false;
            }
        }
        async function clear() {
            if (state.phase !== "ready") return false;
            const previous = state;
            publish({ ...state, phase: "clearing", message: fwText("Clearing scan…") });
            try {
                if (!await invoke("storage_clear_scan", { jobId: previous.jobId })) throw new Error(fwText("Scan was not cleared"));
                publish({ phase: "idle", report: null, jobId: null, message: fwText("Scan cleared.") });
                return true;
            } catch (error) {
                publish({ ...previous, message: fwText(String(error.message || error)) });
                return false;
            }
        }
        function beginMutation() {
            if (!["idle", "ready"].includes(state.phase)) return null;
            publish({ phase: "mutating", report: null, jobId: null, message: fwText("Storage operation in progress. A new scan will be required.") });
            let released = false;
            return () => {
                if (released) return;
                released = true;
                publish({ phase: "idle", report: null, jobId: null, message: fwText("Storage operation ended. Run a new scan.") });
            };
        }
        return Object.freeze({ scan, cancel, clear, beginMutation, snapshot: () => state,
            subscribe(listener) { listeners.add(listener); return () => listeners.delete(listener); } });
    }

    function scopeRequest(jobId, scope, directories, offset) {
        return { jobId, scope, directories, offset, limit: PAGE_SIZE };
    }

    function invoke(command, args) {
        return window.__TAURI__.core.invoke(command, args);
    }
    const session = createSession(invoke, jobId, () => globalThis.FileonautWorkspaceSettings.scanPreferences(localStorage));
    let prefillHandler = null;
    function canPrefill(path, state) {
        return typeof path === "string" && !!path.trim() && !path.includes("\0") &&
            ["idle", "ready"].includes(state?.phase);
    }
    function prefill(path) {
        return canPrefill(path, session.snapshot()) && !!prefillHandler?.(path);
    }
    function usageLevel(percent) {
        return percent >= 90 ? "critical" : percent >= 80 ? "warning" : "normal";
    }
    globalThis.FileonautStorageDisk = Object.freeze({ formatBytes, createSession, scopeRequest, session, PAGE_SIZE, canPrefill, prefill, usageLevel });
    if (typeof document === "undefined") return;

    function el(tag, cls, text) {
        const node = document.createElement(tag);
        if (cls) node.className = cls;
        if (text !== undefined) node.textContent = text;
        return node;
    }
    function button(text, fn) {
        const node = el("button", "", text);
        node.type = "button";
        node.addEventListener("click", fn);
        return node;
    }
    function status() {
        const node = el("p", "fw-disk-status");
        node.setAttribute("role", "status");
        return node;
    }
    function block(title) {
        const node = el("section", "fw-disk-block");
        node.append(el("h3", "", title));
        return node;
    }
    function metrics(values) {
        const node = el("dl", "fw-disk-metrics");
        for (const [name, value] of values) {
            const item = el("div");
            item.append(el("dt", "", name), el("dd", "", String(value ?? fwText("Unavailable"))));
            node.append(item);
        }
        return node;
    }

    function render(body) {
        if (!window.__TAURI__?.core?.invoke) {
            body.append(el("p", "fw-storage-notice", fwText("This tool requires the desktop application. No operation has been started.")));
            return;
        }
        let disposed = false;
        let volumeBusy = false;
        let volumeOffset = 0;
        let volumeTotal = 0;
        let volumeRows = [];
        let scope = null;
        let scopeOffset = 0;
        let directories = true;
        let requestVersion = 0;
        let reportId = null;
        let scopeBusy = false;
        let picking = false;

        const volumes = block(fwText("Volumes"));
        const volumeStatus = status();
        const volumeList = el("div", "fw-disk-list");
        const capacity = el("div");
        const volumeActions = el("div", "fw-disk-actions");
        const refresh = button(fwText("Refresh volumes"), () => loadVolumes(0));
        const previousVolume = button(fwText("Previous volumes"), () => loadVolumes(volumeOffset - PAGE_SIZE));
        const nextVolume = button(fwText("Next volumes"), () => loadVolumes(volumeOffset + PAGE_SIZE));
        volumeActions.append(refresh, previousVolume, nextVolume);
        volumes.append(volumeActions, volumeStatus, volumeList, capacity);

        const scanner = block(fwText("Directory scan"));
        const label = el("label", "", fwText("Directory path"));
        const root = el("input", "path-input");
        root.type = "text";
        root.id = "fw-storage-directory-path";
        label.htmlFor = root.id;
        root.placeholder = fwText("Absolute directory path");
        const scanActions = el("div", "fw-disk-actions");
        const browse = button(fwText("Browse directory"), async () => {
            picking = true;
            syncScan(session.snapshot());
            try {
                const selected = await window.__TAURI__.dialog.open({ directory: true, multiple: false, title: fwText("Select directory to analyze") });
                if (!disposed && typeof selected === "string" && selected) root.value = selected;
            } catch (error) {
                if (!disposed) scanStatus.textContent = fwText(String(error.message || error));
            } finally {
                picking = false;
                if (!disposed) syncControls(session.snapshot());
            }
        });
        browse.classList.add("path-picker");
        const start = button(fwText("Start scan"), () => {
            if (!root.value.trim()) { scanStatus.textContent = fwText("Enter an absolute directory path."); return; }
            session.scan(root.value);
        });
        const cancel = button(fwText("Cancel scan"), () => session.cancel());
        const clear = button(fwText("Clear scan"), () => session.clear());
        const source = el("div", "fw-picker-row");
        source.append(browse, root);
        scanActions.append(start, cancel, clear);
        const scanStatus = status();
        const scanSummary = el("div");
        scanner.append(label, source, scanActions, scanStatus, scanSummary,
            el("p", "fw-disk-note", fwText("Read-only snapshot. Folder sizes are logical bytes, not physical space reclaimed. Scans are limited to 100,000 visited entries.")));

        const explorer = block(fwText("Scan contents"));
        explorer.hidden = true;
        const scopeTitle = el("p", "fw-disk-path");
        const scopeStatus = status();
        const scopeSummary = el("div");
        const scopeList = el("div", "fw-disk-list");
        const scopeActions = el("div", "fw-disk-actions");
        const home = button(fwText("Scan root"), () => navigate(null));
        let parentIndex = null;
        const parent = button(fwText("Parent folder"), () => navigate(parentIndex));
        const folders = button(fwText("Folders"), () => { directories = true; scopeOffset = 0; loadScope(); });
        const files = button(fwText("Files"), () => { directories = false; scopeOffset = 0; loadScope(); });
        const prev = button(fwText("Previous page"), () => { scopeOffset -= PAGE_SIZE; loadScope(); });
        const next = button(fwText("Next page"), () => { scopeOffset += PAGE_SIZE; loadScope(); });
        const retry = button(fwText("Refresh contents"), () => loadScope());
        scopeActions.append(home, parent, folders, files, prev, next, retry);
        explorer.append(scopeTitle, scopeActions, scopeStatus, scopeSummary, scopeList);
        body.append(volumes, scanner, explorer);

        function syncVolumeControls() {
            refresh.disabled = volumeBusy;
            previousVolume.disabled = volumeBusy || volumeOffset === 0;
            nextVolume.disabled = volumeBusy || volumeOffset + PAGE_SIZE >= volumeTotal;
            for (const node of volumeList.querySelectorAll("button[data-probe]")) node.disabled = volumeBusy;
        }
        function drawVolumes() {
            volumeList.replaceChildren();
            for (const volume of volumeRows) {
                const row = el("div", "fw-disk-row");
                const description = el("div");
                description.append(el("strong", "fw-disk-path", volume.displayRoot),
                    el("small", "fw-disk-note", `${volume.kind} · ${volume.filesystem || fwText("Unknown filesystem")}`));
                const actions = el("div", "fw-disk-actions");
                if (volume.probeSupported && typeof volume.root === "string") {
                    const probe = button(fwText("Capacity"), () => probeVolume(volume));
                    probe.dataset.probe = "true";
                    const use = button(fwText("Use path"), () => { if (!root.disabled) root.value = volume.root; });
                    actions.append(probe, use);
                } else actions.append(el("span", "fw-disk-note", fwText("Probing unavailable")));
                row.append(description, actions);
                volumeList.append(row);
            }
            syncVolumeControls();
        }
        async function loadVolumes(offset) {
            if (volumeBusy || offset < 0) return;
            volumeBusy = true;
            syncVolumeControls();
            volumeStatus.textContent = fwText("Loading volumes…");
            capacity.replaceChildren();
            try {
                const result = await invoke("storage_volume_page", { offset, limit: PAGE_SIZE });
                if (disposed) return;
                volumeRows = result.volumes;
                volumeOffset = result.offset;
                volumeTotal = result.total;
                drawVolumes();
                volumeStatus.textContent = volumeTotal ? fwText("{}–{} of {} volumes", (volumeOffset + 1), (volumeOffset + volumeRows.length), (volumeTotal)) : fwText("No volumes found.");
            } catch (error) {
                if (!disposed) volumeStatus.textContent = fwText("Volume query failed: {}", (error.message || error));
            } finally {
                volumeBusy = false;
                if (!disposed) syncVolumeControls();
            }
        }
        async function probeVolume(volume) {
            if (volumeBusy) return;
            volumeBusy = true;
            syncVolumeControls();
            capacity.replaceChildren(el("p", "", fwText("Reading capacity…")));
            try {
                const info = await invoke("storage_probe_volume", { root: volume.root, mountId: volume.mountId ?? null });
                if (disposed) return;
                const space = info.space;
                const title = el("h4", "fw-disk-path", `${info.label || fwText("Volume")} — ${info.volume.displayRoot}`);
                const nodes = [title, metrics([[fwText("Total"), formatBytes(space.totalBytes)], [fwText("Used"), formatBytes(space.usedBytes)], ["Free", formatBytes(space.freeBytes)], [fwText("Available to caller"), formatBytes(space.availableBytes)]])];
                if (typeof space.usedPercent === "number" && Number.isFinite(space.usedPercent) && space.usedPercent >= 0 && space.usedPercent <= 100) {
                    const progress = el("progress", "fw-disk-capacity");
                    progress.max = 100;
                    progress.value = space.usedPercent;
                    progress.dataset.usage = usageLevel(space.usedPercent);
                    progress.setAttribute("aria-label", fwText("Volume used percentage"));
                    nodes.push(progress, el("p", "fw-disk-note", fwText("{}% used", (space.usedPercent.toFixed(1)))));
                }
                if (space.scope !== "Filesystem") nodes.push(el("p", "fw-disk-note", fwText("Capacity may be limited by the caller's quota.")));
                capacity.replaceChildren(...nodes);
            } catch (error) {
                if (!disposed) capacity.replaceChildren(el("p", "", fwText("Capacity unavailable: {}", (error.message || error))));
            } finally {
                volumeBusy = false;
                if (!disposed) syncVolumeControls();
            }
        }
        function syncControls(state) {
            const busy = ["scanning", "cancelling", "clearing", "mutating"].includes(state.phase);
            root.disabled = busy || picking;
            browse.disabled = busy || picking || !window.__TAURI__?.dialog?.open;
            start.disabled = busy || picking;
            cancel.disabled = state.phase !== "scanning";
            clear.disabled = state.phase !== "ready";
        }
        function syncScan(state) {
            if (disposed) return;
            syncControls(state);
            scanStatus.textContent = state.message;
            const report = state.report;
            if (report) {
                scanSummary.replaceChildren(metrics([[fwText("Root"), report.root ?? fwText("Path not representable")], [fwText("Logical size"), formatBytes(report.logicalBytes)], [fwText("Files"), report.fileCount], [fwText("Folders"), report.directoryCount], [fwText("Empty folders"), report.emptyDirectoryCount]]));
            } else scanSummary.replaceChildren();
            explorer.hidden = state.phase !== "ready";
            if (state.phase !== "ready") {
                requestVersion++;
                reportId = null;
                scopeBusy = false;
            } else if (reportId !== state.jobId) {
                reportId = state.jobId;
                scope = null;
                directories = true;
                scopeOffset = 0;
                loadScope();
            }
        }
        function navigate(index) {
            scope = index;
            scopeOffset = 0;
            directories = true;
            loadScope();
        }
        function syncScopeControls(total = 0) {
            home.disabled = scopeBusy || scope === null;
            parent.disabled = scopeBusy || scope === null;
            folders.disabled = scopeBusy;
            files.disabled = scopeBusy;
            folders.setAttribute("aria-pressed", String(directories));
            files.setAttribute("aria-pressed", String(!directories));
            prev.disabled = scopeBusy || scopeOffset === 0;
            next.disabled = scopeBusy || scopeOffset + PAGE_SIZE >= total;
            retry.disabled = scopeBusy;
        }
        async function loadScope() {
            if (!reportId || disposed) return;
            const version = ++requestVersion;
            const id = reportId;
            const selected = scope;
            const selectedDirectories = directories;
            const offset = scopeOffset;
            const current = () => !disposed && requestVersion === version && session.snapshot().phase === "ready" && session.snapshot().jobId === id;
            scopeBusy = true;
            syncScopeControls();
            scopeList.replaceChildren();
            scopeSummary.replaceChildren();
            scopeTitle.textContent = "";
            scopeStatus.textContent = fwText("Loading contents…");
            let total = 0;
            try {
                const summary = await invoke("storage_scope_summary", { jobId: id, scope: selected });
                if (!current()) return;
                const rows = await invoke("storage_scope_page", scopeRequest(id, selected, selectedDirectories, offset));
                if (!current()) return;
                total = Number(selectedDirectories ? summary.childDirectoryCount : summary.directFileCount);
                parentIndex = summary.parentIndex ?? null;
                scopeTitle.textContent = summary.displayPath;
                scopeSummary.replaceChildren(metrics([[fwText("Logical size"), formatBytes(summary.logicalBytes)], [fwText("Files including descendants"), summary.fileCount], [fwText("Direct folders"), summary.childDirectoryCount], [fwText("Direct files"), summary.directFileCount]]));
                for (const entry of rows) {
                    const row = el("div", "fw-disk-row");
                    const name = entry.name ?? entry.displayPath;
                    const nameNode = selectedDirectories ? button(name, () => navigate(entry.directoryIndex)) : el("span", "fw-disk-path", name);
                    nameNode.title = entry.displayPath;
                    row.append(nameNode, el("span", "", formatBytes(entry.logicalBytes)));
                    scopeList.append(row);
                }
                scopeStatus.textContent = total ? fwText("{}–{} of {} {}{}", offset + 1, offset + rows.length, total, fwText(selectedDirectories ? "folders" : "files"), summary.complete ? "" : fwText(" (partial scan)")) : fwText("No entries in this view.");
            } catch (error) {
                if (current()) scopeStatus.textContent = fwText("Contents unavailable: {}", (error.message || error));
            } finally {
                if (current()) { scopeBusy = false; syncScopeControls(total); }
            }
        }
        const unsubscribe = session.subscribe(syncScan);
        const initial = session.snapshot();
        if (initial.report?.root) root.value = initial.report.root;
        syncScan(initial);
        loadVolumes(0);
        const fill = path => {
            if (disposed || root.disabled || picking) return false;
            root.value = path;
            root.focus();
            return true;
        };
        prefillHandler = fill;
        return () => {
            disposed = true; requestVersion++; unsubscribe();
            if (prefillHandler === fill) prefillHandler = null;
        };
    }

    globalThis.FileonautStorageStudio.registerPanel("disk", render);
})();
