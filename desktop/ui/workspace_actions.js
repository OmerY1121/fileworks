"use strict";

globalThis.fwWorkspace = (() => {

    const panels = Object.values(explorerPanels);
    const api = (action, path = "", name = "") => explorerInvoke("workspace_action", {action, path, name});
    const basename = path => path.split(/[\\/]/).at(-1) || path;
    const parent = path => path.slice(0, path.length - basename(path).length);
    const fail = error => showOperationMessage(fwText(String(error.message || error)), false);
    const guard = fn => (...args) => {
        try { return Promise.resolve(fn(...args)).catch(fail); }
        catch (error) { fail(error); }
    };
    const node = (tag, text = "") => {
        const el = document.createElement(tag);
        el.textContent = text;
        return el;
    };
    function button(label, fn, title = label) {
        const el = node("button", label);
        el.type = "button";
        el.title = title;
        el.setAttribute("aria-label", title);
        el.addEventListener("click", guard(fn));
        return el;
    }
    function field(label, value = "", type = "text") {
        const el = node("input");
        el.type = type;
        el.setAttribute("aria-label", label);
        el.placeholder = label;
        el.value = value;
        return el;
    }
    function dialog(title) {
        const d = node("dialog");
        d.className = "workspace-dialog";
        d.setAttribute("aria-label", title);
        const close = button(fwText("Cancel"), () => d.close());
        d.append(node("h2", title), close);
        d.addEventListener("close", () => d.remove(), {once:true});
        document.body.append(d);
        d.showModal();
        return d;
    }
    function submit(d, title, run) {
        const status = node("p");
        status.setAttribute("role", "alert");
        const apply = button(title, async () => {
            if (apply.disabled || !d.open) return;
            apply.disabled = true;
            status.textContent = fwText("Working…");
            try {
                await run();
                d.close();
            } catch (error) {
                status.textContent = fwText(String(error.message || error));
            } finally { apply.disabled = false; }
        });
        d.append(status, apply);
    }
    function labelInput(d, label, input) {
        const row = node("label", label);
        row.append(input);
        d.append(row);
    }
    const valid = name => name && !/[\\/:*?"<>|\x00-\x1f]|[ .]$/.test(name) &&
        !/^(con|aux|prn|nul|com[1-9]|lpt[1-9])(\.|$)/i.test(name);
    function ensureReady() {
        if (queueRunning || recoveryRunning || window.fileworksTrashRunning || preparingOperation)
            throw Error(fwText("Finish the current operation first."));
    }
    const recent = [];
    let clipboard = null;
    function createFolder(panel) {
        const path = panel.current;
        const d = dialog(fwText("New folder"));
        const input = field(fwText("Folder name"));
        d.append(input);
        input.focus();
        submit(d, fwText("Create folder"), async () => {
            ensureReady();
            if (!valid(input.value)) throw Error(fwText("Invalid folder name"));
            await api("mkdir", path, input.value);
            await panel.navigate(path, false);
        });
    }
    async function preview(panel) {
        const {path, name, bytes: size} = panel.selected;
        const d = dialog(name);
        const type = name.split(".").pop().toLowerCase();
        const image = ["jpg","jpeg","png","gif","webp"].includes(type);
        if (image && size > 8 * 1024 * 1024) {
            d.append(node("p", fwText("This image is large. Open it in the default viewer.")),
                button(fwText("Open"), async () => { d.close(); await api("open", path); }));
            return;
        }
        const content = node("pre");
        const offsets = [0];
        let end = 0;
        const back = button(fwText("Previous page"), () => load(offsets.at(-2), -1));
        const next = button(fwText("Next page"), () => load(end, 1));
        const controls = node("div");
        controls.append(back, next);
        controls.hidden = true;
        if (!image) d.append(content, controls);
        async function load(offset, direction) {
            back.disabled = next.disabled = true;
            const buffer = await explorerInvoke("preview_bytes", {path, offset}).catch(error => {
                d.close();
                throw error;
            });
            if (!d.open) return;
            const bytes = new Uint8Array(buffer);
            if (image) {
                const url = URL.createObjectURL(new Blob([bytes], {type:"image/" + (type === "jpg" ? "jpeg" : type)}));
                const img = node("img");
                img.alt = name;
                img.src = url;
                d.addEventListener("close", () => URL.revokeObjectURL(url), {once:true});
                d.append(img);
                return;
            }
            if (direction > 0) offsets.push(offset);
            if (direction < 0) offsets.pop();
            end = offset + bytes.length;
            content.textContent = new TextDecoder("utf-8", {ignoreBOM: offset !== 0}).decode(bytes);
            content.scrollTop = 0;
            back.disabled = offsets.length === 1;
            next.disabled = !bytes.length || end >= size || bytes.length < 512 * 1024 - 3;
            controls.hidden = back.disabled && next.disabled;
        }
        await load(0, 0);
    }
    const open = guard((panel, action) => api(action, panel.selected.path));
    function native(panel, create, entries = [...panel.marked]) {
        if (!entries.length || panel.busy) return;
        const paths = entries.map(item => item.path);
        const d = dialog(create ? fwText("Create ZIP or 7Z") : fwText("Extract archive"));
        const dest = field(fwText("Destination"), FileWorksArchiveExplorer.propose(paths, create ? "create" : "extract",
            (panel.allEntries || []).map(e => e.path).filter(Boolean)));
        const format = node("select");
        for (const ext of ["zip","7z"]) format.add(new Option(ext.toUpperCase(), ext));
        if (create) {
            labelInput(d,fwText("Archive format"),format);
            format.onchange = () => {dest.value = dest.value.replace(/\.(zip|7z)$/i, "." + format.value);};
        }
        d.append(node("pre",paths.join("\n")));
        labelInput(d,fwText("Destination"),dest);
        d.append(button(fwText("Choose folder"), async () => {
            const folder = await window.__TAURI__.dialog.open({directory:true});
            if (folder) dest.value = joinedPath(folder,basename(dest.value));
        }));
        const password = field(fwText("Password (optional)"), "", "password");
        password.autocomplete = "new-password";
        labelInput(d,fwText("Password (optional)"),password);
        const repeat = field(fwText("Repeat password"), "", "password");
        repeat.autocomplete = "new-password";
        if (create) labelInput(d,fwText("Repeat password"),repeat);
        d.append(node("small", fwText("Up to 100,000 entries, 64 GiB per file and 256 GiB total. Existing destinations are never replaced.")));
        d.addEventListener("close", () => {password.value = repeat.value = "";});
        submit(d,create ? fwText("Create Archive") : fwText("Extract"), async () => {
            ensureReady();
            if (create && password.value !== repeat.value) throw Error(fwText("Passwords do not match."));
            if (create && !dest.value.toLowerCase().endsWith("." + format.value)) throw Error(fwText("Check the archive extension."));
            await explorerInvoke("native_archive",{paths,destination:dest.value,password:password.value,create});
            await refreshExplorerPanels();
            showOperationMessage(fwText("Operation completed."),true);
        });
    }
    async function undo() {
        ensureReady();
        const rows = await explorerInvoke("list_operation_history");
        const entry = rows.find(row => row.actions.some(a => a.startsWith("undo-")));
        if (!entry) throw Error(fwText("No reversible operation found."));
        selectHistoryEntry(entry);
        const action = entry.actions.find(a => a.startsWith("undo-"));
        byId("recovery-action").value = action;
        if (action === "undo-copy" && entry.destination)
            byId("recovery-target").value = entry.destination + ".undo-" + Date.now();
        updateRecoveryForm();
    }
    function selection(panel) {
        const items = [...panel.marked];
        if (!items.length || panel.busy || items.some(e => !e.path || !["file","directory"].includes(e.kind)))
            throw Error(fwText("Select files or folders first."));
        return items;
    }
    async function capture(items) {
        const snapshot = [];
        for (const item of items) {
            const expectedIdentity = await explorerInvoke("capture_source_identity",{source:item.path});
            snapshot.push({...item,expectedIdentity});
        }
        return snapshot;
    }
    async function remember(panel, action) {
        clipboard = null;
        const items = await capture(selection(panel));
        clipboard = {action,items};
        showOperationMessage(fwText("Ready to paste: {}",items.length),true);
    }
    const key = path => path.replaceAll("\\","/").replace(/\/+$/,"").toLowerCase();
    async function plan(items, target, action, policy, prefix) {
        const jobs = [];
        const existing = new Set();
        let skipped = 0;
        async function visit(list, folder, depth) {
            if (depth > 40 || jobs.length > 4096) throw Error(fwText("Too many entries"));
            const listing = await explorerInvoke("list_directory",{path:folder});
            if (listing.skipped) throw Error(fwText("The destination cannot be fully inspected."));
            const names = new Map(listing.entries.map(item => [key(item.name),item]));
            for (const [index,item] of list.entries()) {
                if (jobs.length >= 4096) throw Error(fwText("Too many entries"));
                let name = item.name;
                if (action === "rename") {
                    const dot = name.lastIndexOf(".");
                    const ext = dot > 0 && item.kind === "file" ? name.slice(dot) : "";
                    name = prefix + String(index+1).padStart(3,"0") + ext;
                }
                if (!valid(name)) throw Error(fwText("Invalid folder name"));
                let destination = joinedPath(folder,name);
                const from = key(item.path);
                if ((item.kind === "directory" && (key(folder).startsWith(from+"/") || key(folder) === from)) ||
                    (action === "move" && key(destination) === from)) throw Error(fwText("Choose a different folder."));
                const conflict = names.get(key(name));
                if (conflict && action === "copy" && policy === "merge" && item.kind === "directory" &&
                    conflict.kind === "directory" && from !== key(destination)) {
                    const contents = await explorerInvoke("list_directory",{path:item.path});
                    if (contents.skipped || contents.entries.some(e=>!e.path || !["file","directory"].includes(e.kind)))
                        throw Error(fwText("Cannot merge links or unreadable items."));
                    await visit(await capture(contents.entries),destination,depth+1);
                    continue;
                }
                if (conflict) {
                    if (policy === "skip") {skipped++;continue;}
                    if (policy === "reject") throw Error(fwText("Destination already exists") + " · " + name);
                    const dot = name.lastIndexOf(".");
                    const at = item.kind === "file" && dot > 0 ? dot : name.length;
                    let n = 2;
                    do {
                        name = item.name.slice(0,at) + " (" + n++ + ")" + item.name.slice(at);
                    } while (names.has(key(name)));
                    destination = joinedPath(folder,name);
                }
                if (from === key(destination) || existing.has(key(destination))) throw Error(fwText("Choose a different folder."));
                names.set(key(name),{kind:"reserved"});
                existing.add(key(destination));
                jobs.push({source:item.path,destination,action,expectedIdentity:item.expectedIdentity,
                    policy:"reject",backup:null,allowPolicy:false});
            }
        }
        await visit(items,target,0);
        if (!jobs.length) throw Error(fwText("No changes to apply."));
        return {jobs,skipped};
    }
    function transfer(items, folder, action, pasted = null) {
        const d = dialog(fwText("Review file operations"));
        const target = field(fwText("Destination"),folder);
        const prefix = field(fwText("Name prefix"),fwText("File") + "-");
        const policy = node("select");
        policy.add(new Option(fwText("Keep both"),"both"));
        policy.add(new Option(fwText("Skip"),"skip"));
        policy.add(new Option(fwText("Stop on conflict"),"reject"));
        if (action === "copy") policy.add(new Option(fwText("Merge folders and keep both files"),"merge"));
        if (action === "rename") {
            policy.value = "reject";
            labelInput(d,fwText("Name prefix"),prefix);
        } else {
            labelInput(d,fwText("Destination"),target);
            d.append(button(fwText("Choose folder"), async () => {
                const folder = await window.__TAURI__.dialog.open({directory:true});
                if (folder) {target.value=folder;reset();}
            }));
            labelInput(d,fwText("If the destination already exists"),policy);
        }
        const before = node("pre",items.map(item=>item.path).join("\n"));
        const status = node("p");
        const review = button(fwText("Preview changes"),async () => {
            reset();
            const stamp = revision;
            try {
                const result = await plan(items,target.value,action,policy.value,prefix.value);
                if (!d.open || stamp !== revision) return;
                jobs = result.jobs;
                before.textContent = jobs.map(j=>j.source+" → "+j.destination).join("\n");
                status.textContent = fwText("{} planned · {} skipped",jobs.length,result.skipped);
                apply.disabled=false;
            } catch (e) {status.textContent=fwText(String(e.message||e));}
        });
        const apply = button(fwText("Add to queue"), () => {
            if (!jobs || apply.disabled || !d.open) return;
            ensureReady();
            for (const request of jobs) {
                const job = {...request,id:"job-"+Date.now()+"-"+(++jobCounter),state:"queued",
                    message:fwText("Waiting for execution"),progress:null,cancelRequested:false};
                operationQueue.push(job);
                createJobElement(job);
                updateJob(job);
            }
            if (pasted && clipboard === pasted && action === "move") clipboard = null;
            byId("queue-empty").hidden = false;
            d.close();
            showOperationMessage(fwText("Operation added to queue."),true);
            runQueue();
        });
        let jobs, revision=0;
        function reset() {revision++;jobs=null;apply.disabled=true;status.textContent="";}
        d.addEventListener("input",reset);
        reset();
        d.append(node("strong",fwText(action)),before,status,review,apply);
    }
    const batch = guard(async (panel,action,target) => {
        const folder = target || (action === "rename" ? panel.current :
            panels.find(other => other!==panel && !other.element.hidden)?.current || "");
        const items = await capture(selection(panel));
        transfer(items,folder,action);
    });
    function paste(panel) {
        if (!clipboard) throw Error(fwText("Copy or cut a selection in FileWorks first."));
        transfer(clipboard.items,panel.current,clipboard.action,clipboard);
    }
    function commands(panel) {
        const items=[];
        const add=(label,fn)=>items.push({label,run:guard(fn)});
        if (panel.selected?.kind==="file") {
            add(fwText("Preview"),()=>preview(panel));
            if (/\.(zip|7z|rar)$/i.test(panel.selected.path))
                add(fwText("Extract with password"),()=>native(panel,false));
        }
        if (panel.selected) add(fwText("Show in Explorer"),()=>open(panel,"reveal"));
        if (panel.marked.size) {
            add(fwText("Create ZIP or 7Z"),()=>native(panel,true));
            add(fwText("Copy"),()=>remember(panel,"copy"));
            add(fwText("Cut"),()=>remember(panel,"move"));
            add(fwText("Rename"),()=>panel.marked.size>1 ? batch(panel,"rename") : beginFileOperation("rename"));
        }
        if (clipboard) add(fwText("Paste"),()=>paste(panel));
        add(fwText("New folder"),()=>createFolder(panel));
        return items;
    }
    function menu(panel) {
        const d=dialog(fwText("File actions"));
        for (const action of commands(panel)) d.append(button(action.label,()=>{d.close();action.run();}));
        d.append(button(fwText("Undo"),()=>{d.close();return undo();}));
    }
    function places(panel) {
        const d=dialog(fwText("Quick access"));
        for (const [key,title] of [["desktop",fwText("Desktop")],["downloads",fwText("Downloads")],["documents",fwText("Documents")]]) {
            d.append(button(title,async()=>{d.close();await panel.navigate(await api("known","",key));}));
        }
        d.append(node("strong",fwText("Recent folders")));
        for (const path of recent) d.append(button(path,()=>{d.close();return panel.navigate(path);}));
    }
    function install(panel) {
        const nav=panel.element.querySelector(".navigation-buttons");
        const search=field(fwText("Filter by name"),"","search");
        const strip=node("div");
        strip.className="folder-tabs";
        panel.element.querySelector(".panel-navigation").before(strip);
        const tabs=[{path:panel.current,history:panel.history}];
        let current=0;
        function redraw(){
            strip.hidden=tabs.length===1;
            strip.replaceChildren();
            tabs.forEach((tab,i)=>{
                const el=button(basename(tab.path),()=>switchTo(i),tab.path);
                el.setAttribute("aria-pressed",String(i===current));
                strip.append(el);
            });
            strip.append(button("×",closeTab,fwText("Close tab")));
        }
        async function switchTo(i) {
            if (i===current || panel.busy) return;
            const previous=current;
            current=i;
            panel.history=tabs[i].history;
            if (!await panel.navigate(tabs[i].path,false)) {
                current=previous;
                panel.history=tabs[current].history;
                panel.updateControls();
            }
            redraw();
        }
        function addTab() {
            if (panel.busy || !panel.current) return;
            tabs.push({path:panel.current,history:[]});
            return switchTo(tabs.length-1);
        }
        async function closeTab(){
            if (panel.busy || tabs.length===1) return;
            const old=current;
            await switchTo(current===0?1:current-1);
            if (old===current) return;
            tabs.splice(old,1);
            if (current>old) current--;
            redraw();
        }
        const heads=[...panel.element.querySelectorAll(".file-heading span")];
        const columns=["name","bytes","modified"];
        let sort="",direction=1;
        const collator = new Intl.Collator(fileWorksLocale,{numeric:true,sensitivity:"base"});
        function filter(){
            if (panel.busy || !panel.allEntries) return;
            const query=search.value.toLocaleLowerCase(fileWorksLocale);
            panel.entries=panel.allEntries.filter(e=>e.name.toLocaleLowerCase(fileWorksLocale).includes(query));
            if (sort) panel.entries.sort((a,b)=>direction*(sort==="name" ? collator.compare(a.name,b.name) :
                (a[sort]??-1)-(b[sort]??-1)));
            panel.marked.clear();
            panel.selected=panel.anchor=null;
            panel.render();
            if (!panel.entries.length && query) panel.showMessage(fwText("No matches"));
            panel.status.textContent=fwText("{} items",panel.entries.length)+(panel.skipped ? fwText(" · {} inaccessible entries",panel.skipped):"");
            panel.updateControls();
        }
        search.oninput=filter;
        heads.forEach((head,i)=>{
            const control=button(head.textContent,()=>{
                direction=sort===columns[i]?-direction:1;
                sort=columns[i];
                heads.forEach(h=>h.removeAttribute("data-order"));
                head.dataset.order=direction===1?"↑":"↓";
                filter();
            });
            head.replaceChildren(control);
        });
        panel.onDirectory=()=>{
            search.value="";
            sort="";
            heads.forEach(h=>h.removeAttribute("data-order"));
            tabs[current].path=panel.current;
            const old=recent.indexOf(panel.current);
            if(old>=0) recent.splice(old,1);
            recent.unshift(panel.current);
            if(recent.length>10) recent.pop();
            redraw();
        };
        if(panel.current)panel.onDirectory();
        else strip.hidden=true;
        nav.append(button("＋",addTab,fwText("New tab")),button("☰",()=>places(panel),fwText("Quick access")),
            button("…",()=>menu(panel),fwText("File actions")),search);
        panel.list.addEventListener("contextmenu",event=>{
            if(event.defaultPrevented || !panel.current || panel.busy) return;
            event.preventDefault();
            menu(panel);
        });
        panel.element.addEventListener("keydown",guard(async event=>{
            if (event.defaultPrevented || event.repeat || event.target.closest("input,textarea,select") ||
                panel.busy || document.querySelector("dialog[open]")) return;
            const keyName=event.key.toLowerCase();
            if (event.ctrlKey && !event.altKey) {
                switch (keyName) {
                    case "c": return remember(panel,"copy");
                    case "x": return remember(panel,"move");
                    case "v": return paste(panel);
                    case "z": return undo();
                    case "t": return addTab();
                    case "w": return closeTab();
                    case "f": search.focus();search.select();return;
                    case "n": if (event.shiftKey) createFolder(panel);return;
                }
            }
            if (keyName==="f2" && panel.marked.size>1) batch(panel,"rename");
            if (keyName===" " && panel.selected?.kind==="file") await preview(panel);
        }));
        panel.element.addEventListener("keydown",event=>{
            if (event.target.closest("input,textarea,select") || event.defaultPrevented) return;
            if ((event.ctrlKey && ["c","x","v","z","t","w","f","n"].includes(event.key.toLowerCase())) ||
                (event.key===" " && panel.selected?.kind==="file")) event.preventDefault();
        });
    }
    // Pointer gestures avoid WebView2's native file drop interception.
    let drag;
    document.addEventListener("pointerdown",event=>{
        if (event.button!==0 || !dualPane || !event.target.closest(".file-row")) return;
        const source=panels.find(p=>p.list.contains(event.target));
        if (!source || source.busy) return;
        const row=event.target.closest(".file-row");
        const entry=source.entries[[...source.list.children].indexOf(row)];
        if (!entry?.path || !["file","directory"].includes(entry.kind)) return;
        drag={source,row,entry};
    });
    function clear(){
        drag=null;
        panels.forEach(p=>p.element.classList.remove("drop-target"));
    }
    document.addEventListener("pointermove",e=>{
        if (!drag) return;
        for (const p of panels) p.element.classList.toggle("drop-target",
            p!==drag.source && p.element.contains(e.target));
    });
    document.addEventListener("pointercancel",clear);
    window.addEventListener("blur",clear);
    document.addEventListener("pointerup",e=>{
        if (!drag) return;
        const {source,row,entry}=drag;
        clear();
        const target=panels.find(p=>p!==source && p.element.contains(e.target));
        if (!target?.current || target.busy || !row.isConnected) return;
        if (!source.marked.has(entry)) source.select(entry,row);
        batch(source,e.shiftKey?"move":"copy",target.current);
    });
    panels.forEach(install);
    document.addEventListener("keydown",event=>{
        if (byId("explorer-view").hidden || !activeExplorerPanel || event.defaultPrevented ||
            event.target.closest("dialog,input,textarea,select,.file-panel") || !event.ctrlKey ||
            !["c","x","v","z","t","w","f"].includes(event.key.toLowerCase())) return;
        event.preventDefault();
        activeExplorerPanel.element.dispatchEvent(new KeyboardEvent("keydown",{
            key:event.key,ctrlKey:true,cancelable:true
        }));
    });
    return {commands,menu,open,native,batch};
})();
