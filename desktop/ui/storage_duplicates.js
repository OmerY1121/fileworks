(() => {
    "use strict";
    const PAGE_SIZE = 50, MAX_PATHS = 4096;
    const disk = globalThis.FileWorksStorageDisk;
    const index = n => Number.isSafeInteger(n) && n >= 0;
    const bytes = n => typeof n === "string" && /^\d{1,39}$/.test(n);
    const positive = n => index(n) && n > 0;
    const errorText = error => String(error?.message || error);
    let sequence = 0;
    const nextId = () => `duplicates-${Date.now()}-${++sequence}-${Array.from(crypto.getRandomValues(new Uint8Array(16)), b => b.toString(16).padStart(2,"0")).join("")}`;
    function validateSummary(report, id) {
        if (report?.jobId !== id || typeof report.complete !== "boolean" || typeof report.completion !== "string" || report.hashAlgorithm !== "BLAKE3" || !index(report.groupCount) || !index(report.independentCopies) || !index(report.scannedFiles) || !bytes(report.redundantLogicalBytes) || report.physicalSavingsGuaranteed !== false) throw new Error("Invalid duplicate report");
        return Object.freeze({ ...report });
    }
    function validatePage(kind, rows, offset, total, group) {
        if (!index(offset) || !index(total) || offset > total || !Array.isArray(rows) || rows.length !== Math.min(PAGE_SIZE, total - offset)) throw new Error("Invalid duplicate page");
        const valid = rows.every((row, i) => {
            if (!row) return false;
            if (kind === "group") return row.groupIndex === offset+i && bytes(row.logicalBytes) && index(row.independentCopies) && row.independentCopies >= 2 && bytes(row.redundantLogicalBytes) && BigInt(row.redundantLogicalBytes) === BigInt(row.logicalBytes)*BigInt(row.independentCopies-1) && typeof row.contentHash === "string";
            if (kind === "copy") return row.copyIndex === offset+i && positive(row.pathCount) && typeof row.firstDisplayPath === "string" && row.logicalBytes === group.logicalBytes;
            return kind === "path" && row.pathIndex === offset+i && typeof row.displayPath === "string" && (row.path === null || typeof row.path === "string");
        });
        if (!valid) throw new Error("Invalid duplicate page");
        return rows.map(row => Object.freeze({...row}));
    }
    function createSession(invoke, directory, idFactory = nextId) {
        const listeners = new Set(), selected = new Map();
        let state = Object.freeze({phase:"idle", directoryJobId:null, jobId:null, report:null, message:""});
        let directoryReport = null, directoryPhase = null;
        const busy = () => ["scanning","cancelling","clearing"].includes(state.phase);
        const publish = next => { state = Object.freeze(next); for (const fn of listeners) fn(state); };
        function sync(current) {
            if (directoryPhase === current.phase && directoryReport === current.report && state.directoryJobId === (current.phase === "ready" ? current.jobId : null)) return;
            directoryReport = current.report; directoryPhase = current.phase;
            selected.clear();
            publish({phase:"idle", directoryJobId:current.phase === "ready" ? current.jobId : null, jobId:null, report:null, message:current.phase === "ready" ? "Ready to find exact duplicates." : "Start a directory scan in Disk Analyzer first."});
        }
        directory.subscribe(sync); sync(directory.snapshot());
        const current = (job, dir) => state.jobId === job && state.directoryJobId === dir && directory.snapshot().phase === "ready" && directory.snapshot().jobId === dir;
        function selection() {
            const entries = [...selected.values()];
            return {directoryJobId:state.directoryJobId, duplicateJobId:state.jobId, selections:entries.map(e=>[e.groupIndex,e.copyIndex]), pathCount:entries.reduce((n,e)=>n+e.pathCount,0), logicalBytes:entries.reduce((n,e)=>n+BigInt(e.logicalBytes),0n).toString()};
        }
        async function scan() {
            if (busy() || directory.snapshot().phase !== "ready" || !state.directoryJobId) return false;
            const dir = state.directoryJobId, job = idFactory(); selected.clear();
            publish({...state, phase:"scanning", jobId:job, report:null, message:"Finding exact duplicates…"});
            try {
                const report = validateSummary(await invoke("storage_scan_duplicates", {jobId:job,directoryJobId:dir}),job);
                if (!current(job,dir)) return false;
                publish({...state,phase:"ready",report,message:report.complete ? "Duplicate scan completed." : "Incomplete duplicate scan. Cleanup selection is disabled."}); return true;
            } catch (e) {
                if (current(job,dir)) publish({...state,phase:"idle",jobId:null,report:null,message:errorText(e)});
                return false;
            }
        }
        async function cancel() {
            if (state.phase !== "scanning") return false;
            const {jobId:job,directoryJobId:dir} = state;
            publish({...state,phase:"cancelling",message:"Requesting cancellation…"});
            try {
                const accepted = await invoke("storage_cancel_duplicates",{jobId:job});
                if (current(job,dir) && state.phase === "cancelling") publish({...state,phase:accepted === true ? "cancelling" : "scanning",message:accepted === true ? "Cancellation requested; waiting for scan to stop." : "Cancellation not accepted; waiting for scan result."});
                return accepted === true;
            } catch(e) {
                if (current(job,dir) && state.phase === "cancelling") publish({...state,phase:"scanning",message:errorText(e)});
                return false;
            }
        }
        async function clear() {
            if (state.phase !== "ready") return false;
            const previous=state, {jobId:job,directoryJobId:dir}=state;
            publish({...state,phase:"clearing",message:"Clearing duplicate report…"});
            try {
                if (await invoke("storage_clear_duplicates",{jobId:job}) !== true) throw new Error("Duplicate report was not cleared");
                if (!current(job,dir)) return false;
                selected.clear(); publish({...state,phase:"idle",jobId:null,report:null,message:"Duplicate report cleared."}); return true;
            } catch(e) {
                if(current(job,dir)) publish({...previous,message:errorText(e)});
                return false;
            }
        }
        async function page(kind, report, offset, group, copy) {
            if (state.phase !== "ready" || state.report !== report || !report || !["group","copy","path"].includes(kind)) throw new Error("Duplicate report unavailable");
            if (kind !== "group" && (!group || !index(group.groupIndex) || group.groupIndex >= report.groupCount || !positive(group.independentCopies))) throw new Error("Invalid group");
            if (kind === "path" && (!copy || !index(copy.copyIndex) || copy.copyIndex >= group.independentCopies || !positive(copy.pathCount))) throw new Error("Invalid copy");
            const {jobId:job,directoryJobId:dir}=state;
            const total=kind === "group" ? report.groupCount : kind === "copy" ? group.independentCopies : copy.pathCount;
            if (!index(offset) || offset > total || offset % PAGE_SIZE) throw new Error("Invalid page offset");
            const args={jobId:job,directoryJobId:dir,offset,limit:PAGE_SIZE};
            if(kind!=="group") args.groupIndex=group.groupIndex;
            if(kind==="path") args.copyIndex=copy.copyIndex;
            const rows=await invoke(`storage_duplicate_${kind}_page`,args);
            if(!current(job,dir)||state.phase!=="ready"||state.report!==report) throw new Error("Duplicate report changed");
            return validatePage(kind,rows,offset,total,group);
        }
        function toggle(report, group, copy, checked) {
            if (state.phase!=="ready" || state.report!==report || !report?.complete || directory.snapshot().report?.complete !== true || !index(group?.groupIndex) || group.groupIndex>=report.groupCount || !positive(group.independentCopies) || !index(copy?.copyIndex) || copy.copyIndex>=group.independentCopies || !positive(copy.pathCount) || !bytes(copy.logicalBytes) || copy.logicalBytes!==group.logicalBytes) return false;
            const key=`${group.groupIndex}:${copy.copyIndex}`;
            if(checked && !selected.has(key)) {
                const count=[...selected.values()].filter(e=>e.groupIndex===group.groupIndex).length;
                if(count>=group.independentCopies-1 || selection().pathCount+copy.pathCount>MAX_PATHS) return false;
                selected.set(key,{groupIndex:group.groupIndex,copyIndex:copy.copyIndex,pathCount:copy.pathCount,logicalBytes:copy.logicalBytes});
            } else if (!checked) selected.delete(key);
            publish({...state}); return true;
        }
        return Object.freeze({snapshot:()=>state,selection,scan,cancel,clear,page,toggle,clearSelection(){if(state.phase!=="ready")return false;selected.clear();publish({...state});return true;},subscribe(fn){listeners.add(fn);return()=>listeners.delete(fn);}});
    }
    const session = createSession((cmd,args)=>window.__TAURI__.core.invoke(cmd,args),disk.session);
    globalThis.FileWorksStorageDuplicates=Object.freeze({createSession,validateSummary,validatePage,session,PAGE_SIZE,MAX_PATHS});
    if(typeof document === "undefined") return;
    function el(tag,cls,text){const node=document.createElement(tag);if(cls)node.className=cls;if(text!==undefined)node.textContent=text;return node;}
    function button(text,fn){const node=el("button","",text);node.type="button";node.addEventListener("click",fn);return node;}
    function render(body){
        if(!window.__TAURI__?.core?.invoke){body.append(el("p","fw-storage-notice","Duplicate Manager requires the desktop application. No operation has been started."));return;}
        let disposed=false, activeReport=null, token=0, loading=false, group=null, copy=null, kind="group", offset=0, rows=[], pageMessage="";
        const section=el("section","fw-disk-block");
        const actions=el("div","fw-disk-actions");
        const start=button("Find exact duplicates",()=>session.scan()), cancel=button("Cancel duplicate scan",()=>session.cancel()), clear=button("Clear duplicate report",()=>session.clear());
        actions.append(button("Open Disk Analyzer",()=>globalThis.FileWorksStorageStudio.controller().open("disk")),start,cancel,clear);
        const status=el("p","fw-disk-status");status.setAttribute("role","status");
        const summary=el("div","fw-disk-list"), selection=el("p","fw-disk-note");selection.setAttribute("role","status");
        const reset=button("Clear selection",()=>session.clearSelection());
        const browser=el("div","fw-disk-block");
        const title=el("h4"), navigation=el("div","fw-disk-actions"), pageStatus=el("p","fw-disk-status"), list=el("div","fw-disk-list");pageStatus.setAttribute("role","status");
        const back=button("Back to groups",()=>load("group",0)), copies=button("Back to copies",()=>load("copy",0,group)), previous=button("Previous duplicate page",()=>load(kind,offset-PAGE_SIZE,group,copy)), next=button("Next duplicate page",()=>load(kind,offset+PAGE_SIZE,group,copy)), refresh=button("Refresh duplicate page",()=>load(kind,offset,group,copy));
        navigation.append(back,copies,previous,next,refresh);browser.append(title,navigation,pageStatus,list);
        section.append(el("h3","","Exact duplicate files"),actions,status,summary,selection,reset,el("p","fw-disk-note","Selections are advisory only. All paths belonging to a selected independent copy are included. At least one independent copy must remain; Guardian must verify it again before cleanup. Logical redundancy is not guaranteed physical savings. No files are moved or deleted here."),browser);body.append(section);
        function paint(){
            if(disposed)return;const s=session.snapshot(), chosen=session.selection();
            start.disabled=!s.directoryJobId||["scanning","cancelling","clearing"].includes(s.phase);cancel.disabled=s.phase!=="scanning";clear.disabled=s.phase!=="ready";
            status.textContent=s.message;summary.replaceChildren();
            if(s.report)summary.append(el("p","",`${s.report.groupCount} groups · ${s.report.independentCopies} independent copies · ${disk.formatBytes(s.report.redundantLogicalBytes)} logical redundancy · BLAKE3`),el("p","fw-disk-note",`${s.report.scannedFiles} files scanned · ${s.report.completion}`));
            const canSelect=s.phase==="ready"&&s.report?.complete&&disk.session.snapshot().report?.complete===true;
            selection.textContent=`${chosen.selections.length} copies selected · ${chosen.pathCount}/${MAX_PATHS} paths · ${disk.formatBytes(chosen.logicalBytes)} logical size${s.report&&!canSelect?" · Selection disabled for incomplete or unavailable scans.":""}`;
            reset.disabled=!chosen.selections.length||s.phase!=="ready";browser.hidden=s.phase!=="ready";
            const total=kind==="group"?s.report?.groupCount??0:kind==="copy"?group?.independentCopies??0:copy?.pathCount??0;
            title.textContent=kind==="group"?"Duplicate groups":kind==="copy"?`Group ${group.groupIndex+1} · Independent copies`:`Copy ${copy.copyIndex+1} · All paths`;
            back.disabled=loading||kind==="group";copies.disabled=loading||kind!=="path";previous.disabled=loading||offset===0;next.disabled=loading||offset+PAGE_SIZE>=total;refresh.disabled=loading;
            pageStatus.textContent=pageMessage||(!total?"No duplicate entries.":`${offset+1}–${Math.min(offset+PAGE_SIZE,total)} of ${total}`);
            list.replaceChildren();
            for(const row of rows){const item=el("div","fw-disk-row");
                if(kind==="group"){
                    const info=el("div");info.append(el("p","",`Group ${row.groupIndex+1} · ${row.independentCopies} copies · ${disk.formatBytes(row.logicalBytes)} each`),el("small","fw-disk-note",`BLAKE3: ${row.contentHash} · ${disk.formatBytes(row.redundantLogicalBytes)} redundant`));item.append(info,button("View copies",()=>load("copy",0,row)));
                }else if(kind==="copy"){
                    const info=el("div");info.append(el("p","fw-disk-path",row.firstDisplayPath),el("small","fw-disk-note",`${row.pathCount} path(s) · ${disk.formatBytes(row.logicalBytes)}`));
                    const label=el("label","fw-duplicate-select");const check=el("input");check.type="checkbox";check.dataset.copyIndex=String(row.copyIndex);check.checked=chosen.selections.some(([g,c])=>g===group.groupIndex&&c===row.copyIndex);check.disabled=loading||!canSelect;label.append(check,document.createTextNode(` Select copy ${row.copyIndex+1}`));
                    check.addEventListener("change",()=>{if(!session.toggle(s.report,group,row,check.checked)){check.checked=!check.checked;pageStatus.textContent="Selection rejected: retain one independent copy and stay within the path limit.";}else list.querySelector(`input[data-copy-index="${row.copyIndex}"]`)?.focus();});
                    item.append(info,label,button("View paths",()=>load("path",0,group,row)));
                }else item.append(el("span","fw-disk-path",row.displayPath));
                for(const b of item.querySelectorAll("button"))b.disabled=loading;list.append(item);
            }
        }
        async function load(target,at,g=null,c=null){
            if(disposed||loading||!activeReport)return;
            const version=++token, report=activeReport;loading=true;pageMessage="Loading duplicate entries…";paint();
            try{const result=await session.page(target,report,at,g,c);if(disposed||token!==version)return;kind=target;offset=at;group=g;copy=c;rows=result;pageMessage="";}
            catch(e){if(!disposed&&token===version)pageMessage=errorText(e);}
            finally{if(!disposed&&token===version){loading=false;paint();}}
        }
        function sync(s){if(s.report!==activeReport){token++;loading=false;activeReport=s.report;kind="group";offset=0;group=null;copy=null;rows=[];pageMessage="";if(s.phase==="ready"&&activeReport){void load("group",0);return;}}paint();}
        const unsubscribe=session.subscribe(sync);sync(session.snapshot());return()=>{disposed=true;token++;unsubscribe();};
    }
    globalThis.FileWorksStorageStudio.registerPanel("duplicates",render);
})();
