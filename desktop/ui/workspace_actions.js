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
    let clipboardRevision = 0;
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
    function storedList(key){
        try{
            const value=JSON.parse(readPreference(key,"[]"));
            return Array.isArray(value)?value:[];
        }catch{return [];}
    }
    function rememberTarget(path){
        const folder=parent(path);
        savePreference("fw.targets",JSON.stringify([folder,...storedList("fw.targets").filter(p=>p!==folder)].slice(0,6)));
    }
    function targets(d,dest){
        const recent=storedList("fw.targets").filter(p=>typeof p==="string");
        if(!recent.length)return;
        const group=node("details");
        group.append(node("summary",fwText("Recent destinations")));
        for(const folder of recent)group.append(button(folder,()=>{dest.value=joinedPath(folder,basename(dest.value));}));
        d.append(group);
    }
    function advancedSearch(panel){
        const d=dialog(fwText("Search subfolders"));
        const query=field(fwText("Filter by name"));
        const extension=field(fwText("Extensions"));
        const min=field(fwText("Minimum MiB"),"","number"),max=field(fwText("Maximum MiB"),"","number");
        const from=field(fwText("Modified from"),"","date"),to=field(fwText("Modified through"),"","date");
        for(const el of [query,extension,min,max,from,to])labelInput(d,el.placeholder,el);
        const result=node("div"),status=node("p");
        result.className="fw-members";
        let generation=0;
        d.append(button(fwText("Search"),async()=>{
            const token=++generation;
            const pending=[panel.current],seen=new Set();
            const suffixes=extension.value.toLowerCase().split(/[,; ]+/).map(v=>v.replace(/^[.]/,"")).filter(Boolean);
            const phrase=query.value.toLocaleLowerCase(fileWorksLocale);
            const low=Number(min.value)*1048576,high=max.value?Number(max.value)*1048576:Infinity;
            const since=from.value?new Date(from.value+"T00:00:00").getTime():-Infinity;
            const until=to.value?new Date(to.value+"T23:59:59.999").getTime():Infinity;
            let matches=0,skipped=0;
            result.replaceChildren();
            while(pending.length && d.open && token===generation){
                const path=pending.pop();
                if(seen.has(path))continue;
                seen.add(path);
                status.textContent=fwText("Working…")+" "+path;
                const data=await explorerInvoke("list_directory",{path}).catch(()=>null);
                if(!d.open || token!==generation)return;
                if(!data){skipped++;continue;}
                skipped+=Number(data.skipped)||0;
                for(const e of data.entries){
                    if(!e.path)continue;
                    if(e.kind==="directory")pending.push(e.path);
                    if(e.kind!=="file"||!e.name.toLocaleLowerCase(fileWorksLocale).includes(phrase) ||
                        (suffixes.length&&!suffixes.some(s=>e.name.toLowerCase().endsWith("."+s))) ||
                        e.bytes<low||e.bytes>high||e.modified*1000<since||e.modified*1000>until)continue;
                    matches++;
                    result.append(button(e.path+" · "+formatFileSize(e.bytes),async()=>{
                        d.close();
                        if(await panel.navigate(path)){
                            const i=panel.entries.findIndex(x=>x.path===e.path);
                            if(i>=0){const row=panel.list.children[i];panel.select(panel.entries[i],row);row.scrollIntoView({block:"nearest"});}
                        }
                    }));
                    if(matches===500){status.textContent=fwText("First 500 results. Narrow your search.");return;}
                }
            }
            if(token===generation)status.textContent=fwText("{} matches · {} skipped",matches,skipped);
        }),status,result);
    }
    function profiles(d,format,fast,entries){
        const group=node("details"),name=field(fwText("Profile name")),saved=node("div");
        const list=storedList("fw.profiles").filter(p=>p&&typeof p.name==="string"&&["7z","zip"].includes(p.format));
        function refresh(){
            saved.replaceChildren();
            for(const p of list)saved.append(button(p.name+" · "+p.format,()=>{
                name.value=p.name;format.value=p.format;fast.checked=p.fast===true;format.onchange();
            }));
        }
        group.append(node("summary",fwText("Compression profiles")),name,button(fwText("Save profile"),()=>{
            const label=name.value.trim();
            if(!label)return;
            const index=list.findIndex(p=>p.name===label);
            if(index>=0)list.splice(index,1);
            list.unshift({name:label,format:format.value,fast:fast.checked});
            savePreference("fw.profiles",JSON.stringify(list));refresh();
        }),saved);
        refresh();
        const estimate=node("p");
        group.append(button(fwText("Estimate size"),async()=>{
            estimate.textContent=fwText("Working…");
            try{
                const bytes=await explorerInvoke("archive_estimate",{paths:entries.map(e=>e.path),fast:fast.checked});
                estimate.textContent=fwText("Sample estimate: {}",formatFileSize(bytes));
            }catch(error){estimate.textContent=String(error);}
        }),estimate);
        d.append(group);
    }
    function portable(){
        const d=dialog(fwText("Portable preferences"));
        const keys=["fw.folders","fw.tags","fw.profiles","fw.archive.fast","fw.archive.format","fileworks.theme","fw.thumbs","fw.targets",
            ...["Preview","Filter by name","New folder","Properties"].map(k=>"fw.key."+k)];
        const status=node("p");
        d.append(node("p",fwText("Includes folder paths. Save beside the app or load on another PC. Licenses stay on this device.")),
            button(fwText("Save preferences"),async()=>{
                const data=Object.fromEntries(keys.map(k=>[k,readPreference(k,"")]).filter(([,v])=>v));
                try{await api("portable","",JSON.stringify(data));status.textContent=fwText("Saved");}
                catch(e){status.textContent=String(e);}
            }),button(fwText("Load preferences"),async()=>{
                try{
                    const data=JSON.parse(await api("portable"));
                    for(const k of keys)if(typeof data[k]==="string")savePreference(k,data[k]);
                    status.textContent=fwText("Restart FileWorks to apply changes.");
                }catch(e){status.textContent=String(e);}
            }),status);
    }

    function native(panel, create, entries = [...panel.marked],here=false,folder=null) {
        if (!entries.length || panel.busy) return;
        const paths = entries.map(item => item.path);
        const d = dialog(create ? fwText("Create ZIP or 7Z") : fwText("Extract archive"));
        const dest = field(fwText("Destination"), FileWorksArchiveExplorer.propose(folder ? [joinedPath(folder,basename(paths[0]))] : paths, create ? "create" : "extract",
            (panel.allEntries || []).map(e => e.path).filter(Boolean)));
        const format = node("select");
        const fast=field(fwText("Fast compression"),"","checkbox");
        fast.checked=readPreference("fw.archive.fast","off")==="on";
        for (const ext of ["zip","7z"]) format.add(new Option(ext.toUpperCase(), ext));
        if (create) {
            labelInput(d,fwText("Archive format"),format);
            const preferred=readPreference("fw.archive.format","zip");
            if(preferred==="7z"){
                format.value="7z";
                dest.value=dest.value.replace(/[.]zip$/i,".7z");
            }
            labelInput(d,fwText("Fast compression"),fast);
            const save=button(fwText("Save compression profile"),()=>{
                savePreference("fw.archive.format",format.value);
                savePreference("fw.archive.fast",fast.checked?"on":"off");
                save.textContent=fwText("Saved");
            });
            d.append(save);
            profiles(d,format,fast,entries);
            format.onchange = () => {dest.value = dest.value.replace(/\.(zip|7z)$/i, "." + format.value);};
        }
        d.append(node("pre",paths.join("\n")));
        labelInput(d,fwText("Destination"),dest);
        if(here){
            dest.value=parent(paths[0]);
            dest.readOnly=true;
            d.append(node("small",fwText("Extract here without replacing existing files.")));
        }else targets(d,dest);
        if(!here)d.append(button(fwText("Choose folder"), async () => {
            const folder = await window.__TAURI__.dialog.open({directory:true});
            if (folder) dest.value = joinedPath(folder,basename(dest.value));
        }));
        const password = field(fwText("Password (optional)"), "", "password");
        password.autocomplete = "new-password";
        labelInput(d,fwText("Password (optional)"),password);
        const repeat = field(fwText("Repeat password"), "", "password");
        repeat.autocomplete = "new-password";
        if (create) {
            labelInput(d,fwText("Repeat password"),repeat);
            const privacy=node("small",fwText("Password-protected ZIP files show names. Choose 7Z with a password to hide names."));
            const hide=button(fwText("Hide file names with 7Z"),()=>{
                format.value="7z";
                format.onchange();
                password.focus();
            });
            const update=()=>{
                privacy.hidden=hide.hidden=!password.value || format.value!=="zip";
            };
            const change=format.onchange;
            format.onchange=()=>{change();update();};
            password.addEventListener("input",update);
            d.append(privacy,hide);
            update();
        }
        d.append(node("small", fwText("Up to 100,000 entries. Check available disk space. Existing destinations are never replaced.")));
        d.addEventListener("close", () => {password.value = repeat.value = "";});
        submit(d,create ? fwText("Create archive") : fwText("Extract"), async () => {
            ensureReady();
            if (create && password.value !== repeat.value) throw Error(fwText("Passwords do not match."));
            if (create && !dest.value.toLowerCase().endsWith("." + format.value)) throw Error(fwText("Check the archive extension."));
            await explorerInvoke("native_archive",{paths,destination:dest.value,password:password.value,create,fast:fast.checked,...(here?{here}:{} )});
            rememberTarget(dest.value);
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
        const revision = ++clipboardRevision;
        clipboard = null;
        let items;
        try {
            items = await capture(selection(panel));
        } catch (error) {
            if (revision === clipboardRevision) throw error;
            return;
        }
        if (revision !== clipboardRevision) return;
        clipboard = {action,items};
        showOperationMessage(fwText("Ready to paste: {}",items.length),true);
    }
    const key = path => path.replaceAll("\\","/").replace(/\/+$/,"").toLowerCase();
    async function plan(items, target, action, policy, prefix) {
        const jobs = [];
        const existing = new Set();
        let skipped = 0;
        const conflicts=[];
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
                if (conflict && conflict.kind!=="reserved") {
                    const detail=e=>[e.name,formatFileSize(e.bytes??null),formatFileDate(e.modified??null)].join(" · ");
                    conflicts.push(detail(item)+"  ⇄  "+detail(conflict));
                }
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
                const finishFolder=crossVolume(action,item,destination);
                jobs.push({kind:item.kind,source:item.path,destination,action:finishFolder?"copy":action,finishFolder,expectedIdentity:item.expectedIdentity,
                    policy:"reject",backup:null,allowPolicy:false});
            }
        }
        await visit(items,target,0);
        if (!jobs.length) throw Error(fwText("No changes to apply."));
        return {jobs,skipped,conflicts};
    }
    function transfer(items, folder, action, pasted = null) {
        const renaming = action === "rename";
        const d = dialog(renaming ? fwText("Rename files") : fwText("Review changes"));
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
            d.append(node("small",fwText("Applies to all conflicts in this batch.")));
        }
        const sources = items.map(item=>item.path).join("\n");
        const before = node("pre",sources);
        const names = node("div");
        function showNames(planned) {
            const table = node("table");
            const header = table.createTHead().insertRow();
            header.append(node("th",fwText("Old name")),node("th",fwText("New name")));
            const body = table.createTBody();
            items.forEach((item,index) => {
                const destination = planned?.[index].destination;
                const name = destination?.split(/[\\/]/).pop();
                body.insertRow().append(node("td",item.name),node("td",name ?? "—"));
            });
            names.replaceChildren(table);
        }
        const status = node("p");
        const review = button(fwText("Preview changes"),async () => {
            reset();
            const stamp = revision;
            try {
                const result = await plan(items,target.value,action,policy.value,prefix.value);
                if (!d.open || stamp !== revision) return;
                jobs = result.jobs;
                if (renaming) showNames(jobs);
                else before.textContent = [...result.conflicts,...jobs.map(j=>j.source+" → "+j.destination)].join("\n");
                status.textContent = fwText("{} planned · {} skipped",jobs.length,result.skipped);
                apply.disabled=false;
            } catch (e) {
                if (d.open && stamp === revision) status.textContent=fwText(String(e.message||e));
            }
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
        function reset() {
            revision++;
            jobs = null;
            apply.disabled = true;
            status.textContent = "";
            if (renaming) showNames(null);
            else before.textContent = sources;
        }
        d.addEventListener("input",reset);
        reset();
        if (renaming) {
            names.className = "rename-list";
            const controls = node("div");
            controls.className = "rename-controls";
            controls.append(d.querySelector("button"),review,apply);
            d.append(node("small",folder),names,status,controls);
            prefix.focus();
        } else {
            d.append(node("strong",fwText(action)),before,status,review,apply);
        }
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
    function repairRar(path){
        const d=dialog(fwText("Repair RAR"));
        const dest=field(fwText("Destination"),path.replace(/[.]rar$/i,".repaired.rar"));
        const password=field(fwText("Password (optional)"),"","password");
        password.autocomplete="off";
        d.addEventListener("close",()=>{password.value="";});
        d.append(node("pre",path),node("p",fwText("Requires a recovery record inside the RAR. The original stays unchanged.")));
        labelInput(d,fwText("Destination"),dest);
        d.append(button(fwText("Choose folder"),async()=>{
            const dir=await window.__TAURI__.dialog.open({directory:true});
            if(dir)dest.value=joinedPath(dir,basename(dest.value));
        }));
        labelInput(d,fwText("Password (optional)"),password);
        submit(d,fwText("Repair RAR"),async()=>{
            ensureReady();
            const destination=dest.value;
            await explorerInvoke("archive_tool",{path,tool:{action:"repairrar",destination,password:password.value}});
            await refreshExplorerPanels();
            showOperationMessage(fwText("Repaired and verified: {}",destination),true);
        });
    }
    function salvageZip(path){
        const d=dialog(fwText("Recover readable ZIP files"));
        const dest=field(fwText("New output folder"),path+".recovered");
        const password=field(fwText("Password (optional)"),"","password");
        password.autocomplete="off";
        d.addEventListener("close",()=>{password.value="";});
        labelInput(d,fwText("Password (optional)"),password);
        d.append(node("pre",path),node("p",fwText("Partial recovery only. Keep the original archive. Encrypted or incomplete files may be skipped.")));
        labelInput(d,fwText("New output folder"),dest);
        d.append(button(fwText("Choose folder"),async()=>{
            const dir=await window.__TAURI__.dialog.open({directory:true});
            if(dir)dest.value=joinedPath(dir,basename(dest.value));
        }));
        submit(d,fwText("Recover readable ZIP files"),async()=>{
            ensureReady();
            const destination=dest.value;
            const files=await explorerInvoke("archive_tool",{path,tool:{action:"salvage",destination,password:password.value}});
            await refreshExplorerPanels();
            const report=dialog(fwText("Recovered files: {}",files.length));
            report.append(node("pre",destination),node("pre",files.map(file=>file.name).join("\n")));
        });
    }
    function checkArchive(path){
        const d=dialog(fwText("Check archive"));
        const input=field(fwText("Password (optional)"),"","password");
        input.autocomplete="off";
        labelInput(d,fwText("Password (optional)"),input);
        const result=node("p");
        result.setAttribute("role","status");
        const check=button(fwText("Check archive"),async()=>{
            check.disabled=true;
            result.textContent=fwText("Working…");
            try{
                await explorerInvoke("archive_tool",{path,tool:{action:"verify",password:input.value}});
                result.textContent=fwText("All entries could be read. No errors detected.");
            }catch(error){
                result.textContent=fwText("Could not verify the archive. Check the password and all parts.")+" "+String(error);
            }finally{input.value="";check.disabled=false;}
        });
        d.append(node("pre",path),check,result);
    }
    async function browseArchive(panel,entry=panel.selected,secret="") {
        const {path,name}=entry;
        if(/[.]part0*1[.]rar$/i.test(name)){native(panel,false,[entry]);return;}
        if(/[.](001|z01)$/i.test(name)){parts(panel,true,entry);return;}
        const d=dialog(name);
        const status=node("p",fwText("Working…"));
        d.append(status,button(fwText("Extract archive"),()=>{
            d.close();native(panel,false,[{path}]);
        }));
        const members=await explorerInvoke("archive_tool",{path,tool:{action:"list",password:secret}})
            .catch(error=>{
                status.textContent=String(error);
                const unlock=field(fwText("Password (optional)"),"","password");
                unlock.autocomplete="off";
                d.append(unlock,button(fwText("Unlock archive"),()=>{
                    d.close();return browseArchive(panel,entry,unlock.value);
                }));
                return null;
            });
        if (!members || !d.open) return;
        const list=node("div");
        list.className="fw-members";
        const search=field(fwText("Filter by name"),"","search");
        const folder=node("strong");
        const root={folders:new Map(),files:[],path:""};
        for (const item of members) {
            const segments=item.name.replaceAll("\\","/").split("/").filter(Boolean);
            const file=item.dir?null:segments.pop();
            let current=root;
            for (const segment of segments) {
                if (!current.folders.has(segment)) current.folders.set(segment,{
                    folders:new Map(),files:[],parent:current,path:current.path+"/"+segment
                });
                current=current.folders.get(segment);
            }
            if (file) current.files.push({...item,file});
        }
        let current=root;
        function choose(item) {
            const details=dialog(fwText("Extract selected file"));
            details.append(node("pre",item.name));
            const dest=field(fwText("Destination"),FileWorksArchiveExplorer.propose([path],"extract",
                (panel.allEntries||[]).map(e=>e.path).filter(Boolean)));
            const password=field(fwText("Password (optional)"),"","password");
            password.autocomplete="off";password.value=secret;
            labelInput(details,fwText("New output folder"),dest);
            details.append(button(fwText("Choose folder"),async()=>{
                const parentDir=await window.__TAURI__.dialog.open({directory:true});
                if (parentDir) dest.value=joinedPath(parentDir,basename(dest.value));
            }));
            targets(details,dest);
            labelInput(details,fwText("Password (optional)"),password);
            const content=node("pre");
            details.append(button(fwText("Preview"),async()=>{
                content.replaceChildren();
                try{
                    const buffer=await explorerInvoke("preview_member",{path,index:item.index,name:item.name,password:password.value});
                    const image=item.name.match(/[.](jpeg|jpg|png|gif|webp)$/i);
                    if(image){
                        const url=URL.createObjectURL(new Blob([buffer],{type:"image/"+image[1].toLowerCase().replace("jpg","jpeg")}));
                        const img=node("img");img.alt=item.name;
                        img.onload=img.onerror=()=>URL.revokeObjectURL(url);img.src=url;content.append(img);
                    }else content.textContent=new TextDecoder("utf-8",{fatal:true}).decode(buffer).slice(0,524288);
                }catch(e){content.textContent=fwText(String(e));}
            }),content);
            submit(details,fwText("Extract"),async()=>{
                ensureReady();
                await explorerInvoke("archive_tool",{path,tool:{action:"extract",index:item.index,
                    name:item.name,destination:dest.value,password:password.value}});
                rememberTarget(dest.value);password.value="";
                await refreshExplorerPanels();
                status.textContent=fwText("Operation completed.")+" "+dest.value;
            });
        }
        function show(dir) { current=dir;search.value="";draw(); }
        function draw(){
            folder.textContent=current.path||"/";
            list.replaceChildren();
            if(current.parent) list.append(button("..",()=>show(current.parent)));
            const match=s=>s.toLocaleLowerCase(fileWorksLocale).includes(search.value.toLocaleLowerCase(fileWorksLocale));
            const entries=[...current.folders].filter(([n])=>match(n)).map(([n,child])=>[n+"/",()=>show(child)]);
            for(const item of current.files) if(match(item.file))
                entries.push([item.file+" · "+formatFileSize(item.size),()=>choose(item)]);
            let offset=0;
            function more(){
                const end=Math.min(offset+150,entries.length);
                for(;offset<end;offset++) list.append(button(...entries[offset]));
                if(offset<entries.length){
                    const next=button(fwText("Next page"),()=>{next.remove();more();});
                    list.append(next);
                }
            }
            more();
        }
        status.textContent=fwText("Choose a file to extract. Unsafe or unreadable entries are omitted.");
        search.oninput=draw;
        d.append(folder,search,list);
        draw();
    }
    function parts(panel,join,entry=panel.selected) {
        const path=entry.path;
        const standard=join && entry.kind==="file";
        const number=field(fwText("Standard .001 parts"),"","checkbox");
        const d=dialog(fwText(join?"Join parts":"Split into parts"));
        const dest=field(fwText("Destination"),join?joinedPath(parent(path),"Restored-"+basename(path).replace(/\.parts$/i,"")):path+".parts");
        const mib=field(fwText("Part size (MiB)"),"100","number");
        mib.min="1";
        const zipParts=standard && /[.](z01|zip[.]001)$/i.test(path);
        const secret=field(fwText("Password (optional)"),"","password");
        secret.autocomplete="off";
        if(zipParts){
            labelInput(d,fwText("Password (optional)"),secret);
            d.addEventListener("close",()=>{secret.value="";});
        }
        if(standard){
            dest.value=joinedPath(parent(path),"Restored-"+basename(path).replace(/[.]001$/i,"").replace(/[.]z01$/i,".zip"));
            if(!zipParts)d.append(node("small",fwText("Raw parts have no checksum. Check that all numbered files are present.")));
        }
        d.append(node("pre",path));
        if(!join){
            labelInput(d,fwText("Part size (MiB)"),mib);
            labelInput(d,fwText("Standard .001 parts"),number);
            d.append(node("small",fwText("To resume, select the same file, destination and part size. Keep the .fwpartial folder.")));
        }
        labelInput(d,fwText("Destination"),dest);
        d.append(button(fwText("Choose folder"),async()=>{
            const dir=await window.__TAURI__.dialog.open({directory:true});
            if(dir)dest.value=joinedPath(dir,basename(dest.value));
        }));
        submit(d,fwText(join?"Join parts":"Split into parts"),async()=>{
            ensureReady();
            const tool={action:standard?"combine":join?"join":number.checked?"number":"split",destination:dest.value};
            if(!join)tool.mib=Number(mib.value);
            if(zipParts)tool.password=secret.value;
            await explorerInvoke("archive_tool",{path,tool});
            await refreshExplorerPanels();
        });
    }
    const tags=new Map(storedList("fw.tags").filter(t=>Array.isArray(t)&&typeof t[0]==="string"&&typeof t[1]?.label==="string"&&typeof t[1]?.color==="string"));
    function properties(panel) {
        const item=panel.selected;
        const d=dialog(fwText("Properties"));
        d.append(node("pre",[item.path,item.kind==="file"?formatFileSize(item.bytes):fwText("Folder"),
            formatFileDate(item.modified)].join("\n")));
        if(item.kind!=="directory")return;
        const tag=field(fwText("Folder label"),tags.get(item.path)?.label||"");
        tag.maxLength=40;
        const color=node("select");
        for(const value of ["🟢","🟠","🔵","🟣","🔴"])color.add(new Option(value,value));
        color.value=tags.get(item.path)?.color||"🟢";
        labelInput(d,fwText("Folder label"),tag);
        labelInput(d,fwText("Color"),color);
        const size=node("p");
        d.append(button(fwText("Calculate folder size"),async()=>{
            size.textContent=fwText("Working…");
            try {size.textContent=formatFileSize(Number(await api("size",item.path)));}
            catch(error){size.textContent=String(error);}
        }),size);
        submit(d,fwText("Save"),async()=>{
            if(tag.value.trim())tags.set(item.path,{label:tag.value.trim(),color:color.value});
            else tags.delete(item.path);
            savePreference("fw.tags",JSON.stringify([...tags]));
            await refreshExplorerPanels();
        });
    }
    function decorate(row,entry) {
        const tag=tags.get(entry.path);
        if(tag)row.querySelector(".file-name").append(node("small",tag.color+" "+tag.label));
        if(!thumbs || entry.kind!=="file" || entry.bytes>2*1024*1024 || !/\.(png|jpe?g|webp)$/i.test(entry.name))return;
        row.fwPath=entry.path;
        thumbnailObserver?.observe(row);
    }
    let thumbs=readPreference("fw.thumbs","off")==="on";
    const thumbnailObserver=typeof IntersectionObserver==="undefined"?null:new IntersectionObserver(items=>{
        for(const {target:row,isIntersecting} of items){
            if(!isIntersecting)continue;
            thumbnailObserver.unobserve(row);
            explorerInvoke("preview_bytes",{path:row.fwPath,offset:0}).then(buffer=>{
                if(!row.isConnected || !thumbs)return;
                const img=node("img");
                img.alt="";
                img.width=img.height=24;
                const url=URL.createObjectURL(new Blob([buffer]));
                img.onload=img.onerror=()=>URL.revokeObjectURL(url);
                img.src=url;
                row.querySelector(".file-name").firstElementChild.replaceWith(img);
            }).catch(()=>{});
        }
    });

    async function recycleFolder(item,copy=null){
        ensureReady();
        if(!recycleSupported)return;
        window.fileworksTrashRunning=true;
        updateOperationButtons();
        try{
            await explorerInvoke("recycle_folder",{source:item.path,copy});
            showOperationMessage(fwText("Operation completed."),true);
        }finally{
            window.fileworksTrashRunning=false;
            await refreshExplorerPanels();
            updateOperationButtons();
        }
    }
    function finishMove(source,copy,file=false) {
        const d=dialog(file?fwText("Finish file move"):fwText("Finish folder move"));
        d.append(node("pre",source+" → "+copy),
            node("p",file?fwText("Cancel to keep both files. Permissions and alternate streams may differ."):fwText("Check the copy before recycling the original. Cancel to keep both folders. Permissions and alternate streams may differ.")));
        submit(d,fwText("Verify and recycle original"),()=>recycleFolder({path:source},copy));
    }
    function crossVolume(action,item,dest){
        return recycleSupported && action==="move" && ["file","directory"].includes(item.kind) &&
            /^[A-Za-z]:/.test(dest) && /^[A-Za-z]:/.test(item.path) && key(item.path[0])!==key(dest[0]);
    }
    function shortcuts() {
        const d=dialog(fwText("Keyboard shortcuts"));
        const choices=[];
        for(const [label,k] of [["Preview"," "],["Filter by name","f"],["New folder","n"],["Properties","p"]]){
            const select=node("select");
            for(const value of [" ","f","n","p","j","k","l","m","u","y"]){
                select.add(new Option(value===" "?fwText("Space"):"Ctrl+"+(value==="n"?"Shift+":"")+value.toUpperCase(),value));
            }
            select.value=readPreference("fw.key."+label,k);
            labelInput(d,fwText(label),select);
            choices.push([label,select]);
        }
        d.append(node("small","Ctrl+Shift+T · "+fwText("Reopen closed tab")));
        submit(d,fwText("Save"),async()=>{
            if(new Set(choices.map(([,s])=>s.value)).size!==choices.length)throw Error(fwText("Choose different shortcuts."));
            for(const [label,s] of choices)savePreference("fw.key."+label,s.value);
        });
    }
    function completion(ok){
        if(readPreference("fw.notify","off")==="on" && window.Notification?.permission==="granted"){
            try{new Notification("FileWorks",{body:fwText(ok?"Operation completed.":"Check the operation queue.")});}
            catch{ /* The queue remains the authoritative record. */ }
        }
    }
    async function toggleNotifications(){
        const on=readPreference("fw.notify","off")!=="on";
        if(on && (!window.Notification || await Notification.requestPermission()!=="granted"))
            throw Error(fwText("Notifications are unavailable."));
        savePreference("fw.notify",on?"on":"off");
    }
    async function drop(paths,panel){
        const d=dialog(fwText("Dropped files"));
        const folder=panel.current;
        d.append(node("pre",paths.join("\n")),button(fwText("Create ZIP or 7Z"),()=>{
            d.close();native(panel,true,paths.map(path=>({path})));
        }));
        for(const action of ["copy","move"])d.append(button(fwText(action),async()=>{
            const items=[];
            for(const path of paths){
                const kind=await api("kind",path);
                items.push({kind,path,name:basename(path)});
            }
            const captured=await capture(items);
            if(!d.open)return;
            d.close();
            transfer(captured,folder,action);
        }));
    }

    function commands(panel) {
        const items=[];
        const add=(label,fn)=>items.push({label,run:guard(fn)});
        if (panel.selected?.kind==="file") {
            add(fwText("Preview"),()=>preview(panel));
            if (/\.(zip|7z|rar)$/i.test(panel.selected.path))
                add(fwText("Extract with password"),()=>native(panel,false));
        }
        if (panel.selected?.kind==="file" && /[.](zip|7z|rar)$/i.test(panel.selected.path))
        {
            const entry=panel.selected;
            add(fwText("Browse archive"),()=>browseArchive(panel,entry));
            add(fwText("Check archive"),()=>checkArchive(entry.path));
            if(/[.]rar$/i.test(entry.path) && !/[.]part[0-9]+[.]rar$/i.test(entry.path))add(fwText("Repair RAR"),()=>repairRar(entry.path));
            if(/[.]zip$/i.test(entry.path))add(fwText("Recover readable ZIP files"),()=>salvageZip(entry.path));
        }
        if (panel.selected?.kind==="file") add(fwText("Split into parts"),()=>parts(panel,false));
        if (panel.selected?.kind==="directory") add(fwText("Join parts"),()=>parts(panel,true));
        if(recycleSupported && panel.selected?.kind==="directory" && panel.marked.size===1){
            const item=panel.selected;
            add(fwText("Recycle folder"),()=>recycleFolder(item));
        }
        if(panel.selected?.kind==="file" && /[.](001|z01)$/i.test(panel.selected.name))add(fwText("Join parts"),()=>parts(panel,true));
        add(fwText("Search subfolders"),()=>advancedSearch(panel));
        add(fwText("Portable preferences"),portable);
        add(fwText("Keyboard shortcuts"),shortcuts);
        add(fwText(readPreference("fw.notify","off")==="on"?"Disable notifications":"Enable notifications"),toggleNotifications);
        if (panel.selected) add(fwText("Properties"),()=>properties(panel));
        add(fwText(thumbs?"Hide thumbnails":"Show thumbnails"),()=>{
            thumbs=!thumbs;savePreference("fw.thumbs",thumbs?"on":"off");return refreshExplorerPanels();
        });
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
        if (panel.marked.size > 1) d.append(node("strong",fwText("{} items",panel.marked.size)));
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
        const closed=[];
        const crumbs=node("div");
        crumbs.className="fw-crumbs";
        panel.input.closest("form").after(crumbs);
        function rebuild(){
            crumbs.replaceChildren();
            const path=panel.current||"";
            const segments=[...path.matchAll(/[^\\/]+/g)];
            if(path.startsWith("/"))crumbs.append(button("/",()=>panel.navigate("/")));
            for(const [i,m] of segments.entries()){
                if(path.startsWith("\\\\") && i===0) continue;
                const target=path.slice(0,m.index+m[0].length)+(i===0 && m[0].endsWith(":")?"\\":"");
                crumbs.append(button(m[0],()=>panel.navigate(target),target));
            }
            crumbs.hidden=crumbs.children.length<2;
        }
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
            closed.push(tabs[old]);
            if(closed.length>10)closed.shift();
            tabs.splice(old,1);
            if (current>old) current--;
            redraw();
        }
        const heads=[...panel.element.querySelectorAll(".file-heading span")];
        const columns=["name","bytes","modified"];
        let sort="",direction=1;
        const collator = new Intl.Collator(fileWorksLocale,{numeric:true,sensitivity:"base"});
        panel.searchInput = search;
        function filter(keepSelection = false){
            if (panel.busy || !panel.allEntries) return;
            const query=search.value.toLocaleLowerCase(fileWorksLocale);
            panel.entries=panel.allEntries.filter(e=>e.name.toLocaleLowerCase(fileWorksLocale).includes(query));
            if (sort) panel.entries.sort((a,b)=>direction*(sort==="name" ? collator.compare(a.name,b.name) :
                (a[sort]??-1)-(b[sort]??-1)));
            if (!keepSelection) {
                panel.marked.clear();
                panel.selected=panel.anchor=null;
            }
            panel.render();
            if (!panel.entries.length && query) panel.showMessage(fwText("No matches"));
            panel.status.textContent=fwText("{} items",panel.entries.length)+(panel.skipped ? fwText(" · {} inaccessible entries",panel.skipped):"");
            if (panel.marked.size) panel.refreshSelection();
            panel.refreshWorkspaceStatus();
            panel.updateControls();
        }
        search.oninput=()=>filter();
        search.addEventListener("keydown",event=>{
            if(event.key==="Escape" && !panel.busy) {
                event.preventDefault();
                search.value="";
                filter();
                panel.list.querySelector(".file-row")?.focus();
            }
        });
        heads.forEach((head,i)=>{
            const control=button(head.textContent,()=>{
                if (panel.busy) return;
                direction=sort===columns[i]?-direction:1;
                sort=columns[i];
                heads.forEach(h=>h.removeAttribute("data-order"));
                head.dataset.order=direction===1?"↑":"↓";
                filter(true);
            });
            head.replaceChildren(control);
        });
        panel.onDirectory=()=>{
            search.value="";
            sort="";
            heads.forEach(h=>h.removeAttribute("data-order"));
            tabs[current].path=panel.current;
            rebuild();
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
            if(!event.altKey && !event.metaKey && (event.ctrlKey || keyName===" ")){
                const action=[["Preview"," "],["Filter by name","f"],["New folder","n"],["Properties","p"]]
                    .find(([label,k])=>readPreference("fw.key."+label,k)===keyName);
                if(action && (keyName!=="n" || event.shiftKey)){
                    event.preventDefault();
                    if(action[0]==="Preview" && panel.selected?.kind==="file")return preview(panel);
                    if(action[0]==="Filter by name"){search.focus();search.select();return;}
                    if(action[0]==="New folder")return createFolder(panel);
                    if(action[0]==="Properties" && panel.selected)return properties(panel);
                    return;
                }
            }
            if (event.altKey && keyName==="enter" && panel.selected) {
                event.preventDefault();
                return properties(panel);
            }
            if (event.ctrlKey && !event.altKey) {
                switch (keyName) {
                    case "c": return remember(panel,"copy");
                    case "x": return remember(panel,"move");
                    case "v": return paste(panel);
                    case "z": return undo();
                    case "t":
                        if(!event.shiftKey)return addTab();
                        if(closed.length){
                            tabs.push(closed.pop());
                            return switchTo(tabs.length-1);
                        }
                        return;
                    case "w": return closeTab();


                }
            }
            if (keyName==="f2" && panel.marked.size>1) batch(panel,"rename");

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
        if(event.button!==0 || !event.target.closest(".file-row"))return;
        if(event.altKey && !event.ctrlKey && !event.shiftKey){
            const panel=panels.find(p=>p.list.contains(event.target));
            const entry=panel?.entries[[...panel.list.children].indexOf(event.target.closest(".file-row"))];
            if(entry?.path && !panel.busy && ["file","directory"].includes(entry.kind)){
                event.preventDefault();
                api("drag",entry.path).catch(fail);
            }
            return;
        }

        const source=panels.find(p=>p.list.contains(event.target));
        if (!source || source.busy) return;
        const row=event.target.closest(".file-row");
        const entry=source.entries[[...source.list.children].indexOf(row)];
        if (!entry?.path || !["file","directory"].includes(entry.kind)) return;
        drag={source,row,entry,x:event.clientX,y:event.clientY};
    });
    function clear(){
        drag=null;
        panels.forEach(p=>p.element.classList.remove("drop-target"));
    }
    function outbound(e){
        if(!drag || !(e.buttons&1) || Math.hypot(drag.x-e.clientX,drag.y-e.clientY)<8)return;
        const {entry}=drag;
        clear();
        api("drag",entry.path).catch(fail);
    }
    document.documentElement.addEventListener("pointerleave",outbound);
    document.addEventListener("pointermove",e=>{
        if(e.clientX<=3 || e.clientY<=3 || e.clientX>=innerWidth-4 || e.clientY>=innerHeight-4)return outbound(e);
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
        if (!dualPane || !target?.current || target.busy || source.busy || !row.isConnected || document.querySelector("dialog[open]")) return;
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
            key:event.key,ctrlKey:true,shiftKey:event.shiftKey,cancelable:true
        }));
    });
    return {crossVolume,finishMove,drop:guard(drop),completion,commands,menu,open,native,batch,decorate,browseArchive:guard(browseArchive)};
})();
