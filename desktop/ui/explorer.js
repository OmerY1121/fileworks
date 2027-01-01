"use strict";

const explorerInvoke =
    window.__TAURI__?.core?.invoke;

let explorerHome = null;
let activeExplorerPanel = null;

let fileDateLocale, fileDateFormatter;
const fileIcons=new Map();
function fileIcon(entry){
    const symbol=fileSymbol(entry);
    if(!fileIcons.has(symbol)){
        const template=document.createElement("template");
        template.innerHTML=icon(symbol);
        fileIcons.set(symbol,template.content.firstElementChild);
    }
    return fileIcons.get(symbol).cloneNode(true);
}

function formatFileSize(bytes) {
    if (bytes === null) return "—";

    const units = ["B", "KB", "MB", "GB", "TB", "PB", "EB"];
    let index = 0;

    while (bytes >= 1024 && index < units.length - 1) {
        bytes /= 1024;
        index++;
    }

    return `${Number(bytes.toFixed(1)).toLocaleString(globalThis.fileonautLocale)} ${units[index]}`;
}

function formatFileDate(timestamp) {
    if (timestamp === null) return "—";

    if(!fileDateFormatter || fileDateLocale!==globalThis.fileonautLocale){
        fileDateLocale=globalThis.fileonautLocale;
        fileDateFormatter=new Intl.DateTimeFormat(fileDateLocale);
    }
    const date=new Date(timestamp*1000);
    return Number.isNaN(date.getTime())?"—":fileDateFormatter.format(date);
}

class ExplorerPanel {
    constructor(id) {
        this.element = document.getElementById(id);
        this.list = this.element.querySelector(".file-list");
        this.input = this.element.querySelector(".path-input");
        this.list.addEventListener("scroll",()=>{
            if(!this.virtual || this.frame)return;
            this.frame=requestAnimationFrame(()=>{
                this.frame=null;
                if(this.virtual)this.drawRows();
            });
        });
        new ResizeObserver(()=>{
            if(this.virtual)this.drawRows(true);
        }).observe(this.list);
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
        if (globalThis.FileonautArchiveExplorer?.external(this.selected)) {
            globalThis.FileonautArchiveExplorer.helper(this, false);
            return;
        }
        if (globalThis.FileonautArchiveExplorer?.isArchive(this.selected)) {
            globalThis.FileonautArchiveExplorer.quick(this, "inspect");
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
        this.list.querySelectorAll(".file-row").forEach(item => {
            const pressed = this.marked.has(item.fwEntry);
            item.classList.toggle("selected", pressed);
            item.setAttribute("aria-pressed", String(pressed));
        });
    }

    rowAt(index) {
        if(index<0 || index>=this.entries.length)return null;
        if(this.virtual && (index<this.first || index>=this.end)){
            this.list.scrollTop=index*this.step;
            this.drawRows(true,index);
        }
        return this.list.querySelector('[data-index="'+index+'"]');
    }

    render(keepScroll=false) {
        this.virtual=this.entries.length>250;
        if(!keepScroll)this.list.scrollTop=0;
        this.drawRows(true);
    }

    drawRows(force=false,target=null) {
        const count=this.entries.length;
        const height=Math.max(28,Math.min(52,Math.round(window.innerHeight*.045)));
        // Keep the scroll range within WebView's CSS layout coordinate space.
        this.step=Math.min(height,16_000_000/Math.max(1,count));
        const visible=Math.ceil(this.list.clientHeight/height)+1;
        const at=target??Math.floor(this.list.scrollTop/this.step);
        if(!force && at>=this.first+6 && at+visible<=this.end-6)return;
        this.first=this.virtual?Math.max(0,Math.min(count-visible,at)-20):0;
        this.end=this.virtual?Math.min(count,at+visible+20):count;
        const focus=this.list.contains(document.activeElement)?document.activeElement.fwEntry:null;
        globalThis.fwWorkspace?.forgetRows(this.list);
        const fragment=document.createDocumentFragment();
        const spacer=px=>{
            if(px<=0)return;
            const space=document.createElement("div");
            space.setAttribute("aria-hidden","true");
            space.style.height=px+"px";
            fragment.append(space);
        };
        if(!count){
            this.showMessage(fwText("This directory is empty."));
            return;
        }
        spacer(this.first*this.step);
        for(let index=this.first;index<this.end;index++){
            const entry=this.entries[index];
            const row = document.createElement("button");

            row.className = "file-row";
            row.dataset.kind = entry.kind;
            row.fwEntry = entry;
            row.dataset.index=index;
            if(this.virtual){
                row.style.height=height+"px";
                row.setAttribute("aria-posinset",String(index+1));
                row.setAttribute("aria-setsize",String(count));
            }
            row.classList.toggle("selected",this.marked.has(entry));
            row.setAttribute("aria-pressed",String(this.marked.has(entry)));
            row.title = entry.name;

            const name = document.createElement("span");
            name.className = "file-name";

            name.append(fileIcon(entry));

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
                const integration = globalThis.FileonautArchiveExplorer;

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
                if(this.virtual && !event.altKey && !event.ctrlKey){
                    const targets={Home:0,End:count-1,ArrowDown:index+1,ArrowUp:index-1,
                        PageUp:Math.max(0,index-visible+1),PageDown:Math.min(count-1,index+visible-1)};
                    if(Object.hasOwn(targets,event.key)){
                        event.preventDefault();
                        const next=this.rowAt(targets[event.key]);
                        if(next){
                            next.focus({preventScroll:true});
                            next.scrollIntoView({block:"nearest"});
                            if(event.shiftKey)this.select(next.fwEntry,next,event);
                        }
                        return;
                    }
                }
                if (event.key === "ContextMenu"
                    || (event.shiftKey && event.key === "F10")) {
                    const integration =
                        globalThis.FileonautArchiveExplorer;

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

        spacer((count-this.end)*this.step);
        this.list.replaceChildren(fragment);
        if(focus){
            const row=Array.from(this.list.children).find(r=>r.fwEntry===focus);
            row?.focus({preventScroll:true});
        }
    }

    showMessage(message) {
        globalThis.fwWorkspace?.forgetRows(this.list);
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
        // These independent IPC calls used to add two sequential round trips.
        const [home, location] = await Promise.allSettled([
            explorerInvoke("home_directory"), explorerInvoke("startup_location")
        ]);
        if(home.status==="rejected")throw home.reason;
        explorerHome=home.value;

        const primary = explorerPanels.primary;
        const startup = location.status==="fulfilled" ? location.value : null;
        let startupError = location.status==="rejected" ? fwText(String(location.reason)) : null;

        if (startup) {
            const opened = await primary.restoreTabs(explorerHome,startup.directory);

            if (opened && startup.selected_name !== null) {
                const index = primary.entries.findIndex(
                    entry => (entry.kind === "file" || startup.archive_action === "create") &&
                        entry.name === startup.selected_name
                );

                const row = primary.rowAt(index);

                if (index >= 0 && row) {
                    primary.select(primary.entries[index], row);
                    row.scrollIntoView({ block: "nearest" });
                    if (startup.archive_action==="browse") {
                        if (/[.](zip|7z|rar|001|z01)$/i.test(primary.selected?.name)) primary.openSelected();
                    } else if (startup.archive_action) {
                        const launch = () => ["here","folder"].includes(startup.archive_action)
                            ? globalThis.fwWorkspace.native(primary,false,[primary.selected],startup.archive_action==="here")
                            : globalThis.FileonautArchiveExplorer.quick(
                            primary, startup.archive_action
                        );
                        if (document.readyState === "complete") launch();
                        else window.addEventListener("load", launch, { once: true });
                    }
                }
            }

            if (!opened) {
                startupError = primary.status.textContent;
                await primary.restoreTabs(explorerHome);
            }
        } else {
            await primary.restoreTabs(explorerHome);
        }

        if (startupError) {
            primary.status.textContent =
                fwText("Startup path unavailable: {}", (startupError));
        }

        if (!explorerPanels.secondary.element.hidden) {
            await explorerPanels.secondary.restoreTabs(explorerHome);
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
        secondary.restoreTabs(explorerHome);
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

document.addEventListener("DOMContentLoaded",initializeExplorer,{once:true});
