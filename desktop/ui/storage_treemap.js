var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";
    const MAX_TILES = 256;
    const LIMITS = [32, 64, 128, 256];
    const count = value => Number.isSafeInteger(value) && value >= 0;
    const bytes = value => typeof value === "string" && /^\d{1,39}$/.test(value);
    const scopeValid = value => value === null || count(value);
    function request(jobId, scope, maxTiles) {
        if (typeof jobId !== "string" || !jobId || !scopeValid(scope) || !LIMITS.includes(maxTiles)) throw new Error(fwText("Invalid treemap request"));
        return { jobId, scope, maxTiles };
    }
    function validateMap(map, scope, limit) {
        const invalid = () => { throw new Error(fwText("Invalid treemap response")); };
        if (!map || map.directoryIndex !== scope || typeof map.displayRoot !== "string" || typeof map.complete !== "boolean" || !bytes(map.logicalBytes) || ![map.totalEntries, map.zeroSizeEntries, map.groupedEntries].every(count) || !Array.isArray(map.tiles) || map.tiles.length > limit || !Array.isArray(map.categories) || map.categories.length > 256) invalid();
        let total = 0n, entries = 0, grouped = 0;
        const indices = new Set();
        for (const tile of map.tiles) {
            if (!tile || !bytes(tile.logicalBytes) || BigInt(tile.logicalBytes) === 0n || !count(tile.entryCount) || tile.entryCount === 0) invalid();
            const r = tile.rect;
            if (!r || ![r.x, r.y, r.width, r.height].every(v => Number.isFinite(v) && v >= 0 && v <= 1 + 1e-9) || r.width <= 0 || r.height <= 0 || r.x + r.width > 1 + 1e-9 || r.y + r.height > 1 + 1e-9) invalid();
            if (tile.kind === "Other") {
                if (grouped || tile.directoryIndex !== null || tile.fileIndex !== null) invalid();
                grouped = tile.entryCount;
            } else {
                const dir = tile.kind === "Directory";
                if ((!dir && tile.kind !== "File") || typeof tile.name !== "string" || typeof tile.displayPath !== "string" || tile.entryCount !== 1 || !count(dir ? tile.directoryIndex : tile.fileIndex) || (dir ? tile.fileIndex : tile.directoryIndex) !== null) invalid();
                const key = `${tile.kind}:${dir ? tile.directoryIndex : tile.fileIndex}`;
                if (indices.has(key)) invalid();
                indices.add(key);
            }
            total += BigInt(tile.logicalBytes);
            entries += tile.entryCount;
        }
        if (total !== BigInt(map.logicalBytes) || entries + map.zeroSizeEntries !== map.totalEntries || grouped !== map.groupedEntries) invalid();
        for (const item of map.categories) if (!item || typeof item.category !== "string" || !bytes(item.logicalBytes) || !bytes(item.fileCount)) invalid();
        return map;
    }
    function percent(part, total) {
        if (!bytes(part) || !bytes(total) || BigInt(total) === 0n) return "—";
        const n = BigInt(part) * 1000n / BigInt(total);
        return `${n / 10n}.${n % 10n}%`;
    }
    function createNavigator(invoke, session, onChange) {
        let disposed = false, busy = false, version = 0, pending = false;
        let limit = 64, id = null, phase = null, stack = [], map = null;
        const publish = (message, loading = false) => {
            if (!disposed) onChange({ map, stack: [...stack], limit, message, loading, ready: phase === "ready" });
        };
        async function load(nextStack = stack) {
            if (disposed || phase !== "ready" || busy) return false;
            busy = true;
            const token = ++version, job = id, scope = nextStack.at(-1) ?? null;
            publish(fwText("Loading treemap…"), true);
            try {
                const result = validateMap(await invoke("storage_treemap", request(job, scope, limit)), scope, limit);
                if (disposed || token !== version || session.snapshot().phase !== "ready" || session.snapshot().jobId !== job) return false;
                map = result;
                stack = [...nextStack];
                publish(result.complete ? "" : fwText("Incomplete scan: the map shows partial results only."));
                return true;
            } catch (error) {
                if (!disposed && token === version) publish(fwText("Treemap unavailable: {}", (error?.message || error)));
                return false;
            } finally {
                busy = false;
                if (pending && !disposed) { pending = false; void load([]); }
            }
        }
        function sync(state) {
            if (disposed || (id === state.jobId && phase === state.phase)) return;
            id = state.jobId; phase = state.phase; version++; map = null; stack = []; pending = false;
            if (phase === "ready") {
                if (busy) { pending = true; publish(fwText("Waiting for previous treemap request…"), true); }
                else void load([]);
            } else publish(phase === "idle" ? fwText("Scan a folder in File and folder sizes first.") : fwText("Wait for the directory scan operation to finish."));
        }
        const unsubscribe = session.subscribe(sync);
        sync(session.snapshot());
        return Object.freeze({
            refresh: () => load(),
            open: index => !busy && map?.tiles.some(t => t.kind === "Directory" && t.directoryIndex === index) && !stack.includes(index) ? load([...stack, index]) : Promise.resolve(false),
            back: () => stack.length ? load(stack.slice(0, -1)) : Promise.resolve(false),
            root: () => load([]),
            setLimit(value) { if (busy || !LIMITS.includes(value) || phase !== "ready") return Promise.resolve(false); limit = value; return load(); },
            dispose() { disposed = true; version++; pending = false; unsubscribe(); }
        });
    }
    globalThis.FileonautStorageTreemap = Object.freeze({ request, validateMap, percent, createNavigator, MAX_TILES });
    if (typeof document === "undefined") return;
    const disk = globalThis.FileonautStorageDisk;
    function el(tag, cls, text) {
        const node = document.createElement(tag);
        if (cls) node.className = cls;
        if (text !== undefined) node.textContent = text;
        return node;
    }
    function svg(tag, attrs) {
        const node = document.createElementNS("http://www.w3.org/2000/svg", tag);
        for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, String(v));
        return node;
    }
    function button(text, action) {
        const node = el("button", "", text); node.type = "button"; node.addEventListener("click", action); return node;
    }
    function tileName(tile) { return tile.kind === "Other" ? fwText("Other ({} entries)", (tile.entryCount)) : tile.name; }
    function render(body) {
        if (!window.__TAURI__?.core?.invoke) {
            body.append(el("p", "fw-storage-notice", fwText("This tool requires the desktop application. No operation has been started."))); return;
        }
        const section = el("section", "fw-disk-block");
        const tools = el("div", "fw-disk-actions");
        const goDisk = button(fwText("Show folder sizes"), () => globalThis.FileonautStorageStudio.controller().open("disk"));
        const back = button(fwText("Parent folder"), () => nav.back());
        const root = button(fwText("Scan root"), () => nav.root());
        const refresh = button(fwText("Refresh map"), () => nav.refresh());
        const select = el("select"); select.id = "fw-treemap-limit";
        for (const limit of LIMITS) { const option = el("option", "", fwText("{} tiles", (limit))); option.value = String(limit); select.append(option); }
        const label = el("label", "", fwText("Tile limit")); label.htmlFor = select.id;
        select.addEventListener("change", () => nav.setLimit(Number(select.value)));
        tools.append(goDisk, back, root, refresh, label, select);
        const status = el("p", "fw-disk-status"); status.setAttribute("role", "status");
        const content = el("div", "fw-treemap-content");
        section.append(el("h3", "", fwText("Directory space map")), tools, status, content);
        body.append(section);
        const nav = createNavigator((command, args) => window.__TAURI__.core.invoke(command, args), disk.session, state => {
            status.textContent = state.message;
            refresh.disabled = select.disabled = state.loading || !state.ready;
            back.disabled = root.disabled = refresh.disabled || !state.stack.length;
            select.value = String(state.limit);
            content.replaceChildren();
            if (!state.map) return;
            const map = state.map;
            content.append(el("h4", "fw-disk-path", map.displayRoot), el("p", "", fwText("{} logical size · {} direct entries", (disk.formatBytes(map.logicalBytes)), (map.totalEntries))));
            if (!map.complete && !state.message.includes(fwText("Incomplete"))) content.append(el("p", "fw-storage-notice", fwText("Incomplete scan: partial results only.")));
            if (map.zeroSizeEntries) content.append(el("p", "fw-disk-note", fwText("{} zero-size entries have no visible area. Use File and folder sizes to browse them.", (map.zeroSizeEntries))));
            if (map.groupedEntries) content.append(el("p", "fw-disk-note", fwText("{} entries are grouped into Other. Increase the tile limit or browse in File and folder sizes.", (map.groupedEntries))));
            const detail = el("p", "fw-treemap-detail", fwText("Select a file or grouped tile for details. Open a directory to zoom in.")); detail.setAttribute("role", "status");
            function activate(tile) {
                if (state.loading) return;
                if (tile.kind === "Directory") { void nav.open(tile.directoryIndex); return; }
                detail.textContent = `${tile.kind === "Other" ? tileName(tile) : tile.displayPath} · ${disk.formatBytes(tile.logicalBytes)} · ${percent(tile.logicalBytes, map.logicalBytes)}${tile.category ? ` · ${tile.category}` : ""}`;
            }
            if (!map.tiles.length) content.append(el("p", "fw-storage-notice", fwText("No non-zero-size entries to visualize.")));
            else {
                const chart = svg("svg", { viewBox: "0 0 1000 600", preserveAspectRatio: "none", class: "fw-treemap-chart", "aria-hidden": "true" });
                const list = el("div", "fw-treemap-list");
                for (const tile of map.tiles) {
                    const { x, y, width, height } = tile.rect;
                    const group = svg("g", { class: `fw-treemap-tile fw-treemap-${tile.kind.toLowerCase()}` });
                    const rect = svg("rect", { x: x * 1000, y: y * 600, width: width * 1000, height: height * 600 });
                    const title = svg("title", {}); title.textContent = `${tileName(tile)} · ${disk.formatBytes(tile.logicalBytes)}`;
                    group.append(rect, title);
                    if (width >= .12 && height >= .06) {
                        const labelBox = svg("svg", { x: x * 1000, y: y * 600, width: width * 1000, height: height * 600, class: "fw-treemap-label" });
                        const text = svg("text", { x: 7, y: 21 });
                        const name = Array.from(tileName(tile)); const max = Math.max(1, Math.floor((width * 1000 - 14) / 16));
                        text.textContent = name.length > max ? name.slice(0, max - 1).join("") + "…" : name.join("");
                        labelBox.append(text);
                        group.append(labelBox);
                    }
                    group.addEventListener("click", () => activate(tile)); chart.append(group);
                    const row = button(`${tile.kind === "Directory" ? fwText("Open folder: ") : fwText("Details: ")}${tileName(tile)}`, () => activate(tile));
                    row.disabled = state.loading;
                    row.append(el("small", "", `${tile.kind} · ${disk.formatBytes(tile.logicalBytes)} · ${percent(tile.logicalBytes, map.logicalBytes)}`)); list.append(row);
                }
                content.append(chart, el("p", "fw-disk-note", fwText("Blue: folders · Green: files · Gray: grouped entries. Area represents logical size, not physical space reclaimed.")), detail, el("h4", "", fwText("Map entries")), list);
            }
            const categories = el("div", "fw-disk-list");
            for (const item of map.categories.filter(item => BigInt(item.fileCount) > 0n)) {
                const row = el("div", "fw-disk-row"); row.append(el("span", "", item.category), el("span", "", fwText("{} files · {} · {}", (item.fileCount), (disk.formatBytes(item.logicalBytes)), (percent(item.logicalBytes, map.logicalBytes))))); categories.append(row);
            }
            if (categories.childElementCount) content.append(el("h4", "", fwText("Category distribution (including descendants)")), categories);
        });
        return () => nav.dispose();
    }
    globalThis.FileonautStorageStudio.registerPanel("treemap", render);
})();
