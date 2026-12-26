var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";
    const disk = globalThis.FileWorksStorageDisk;
    const PAGE = 50;
    const validId = id => typeof id === "string" && /^[A-Za-z0-9_-]{1,128}$/.test(id);
    const decimal = v => typeof v === "string" && /^\d{1,20}$/.test(v) && BigInt(v) <= 18446744073709551615n;
    const index = v => Number.isInteger(v) && v >= 0 && v <= 0xffffffff;
    const errorText = e => fwText(String(e?.message || e));
    function validateEvent(event) {
        const o = event?.observation;
        if (!index(event?.sequence) || event.sequence === 0 || typeof event.observedAt !== "string" || !/^-?\d{1,19}$/.test(event.observedAt) ||
            ![event.initial, event.pathChanged, event.contentChanged, event.metadataChanged].every(v => typeof v === "boolean") ||
            typeof o?.displayPath !== "string" || typeof o.blake3 !== "string" || !/^[a-f0-9]{64}$/.test(o.blake3) || !decimal(o.logicalBytes) ||
            !(o.allocatedBytes === null || decimal(o.allocatedBytes)) || typeof o.category !== "string" || typeof o.hidden !== "boolean" || typeof o.readonly !== "boolean") {
            throw new Error(fwText("Invalid Passport observation"));
        }
        return event;
    }
    function validateRecord(r, expected) {
        if (!validId(r?.id) || (expected !== undefined && r.id !== expected) || !(r.associatedSource === null || validId(r.associatedSource)) || r.historicalObservation !== true) throw new Error(fwText("Invalid Passport record"));
        validateEvent(r.latest);
        return r;
    }
    function validatePage(items, offset, kind) {
        if (!index(offset) || !Array.isArray(items) || items.length > PAGE) throw new Error(fwText("Invalid Passport page"));
        const seen = new Set();
        return items.map((r, i) => {
            if (kind === "history") {
                validateEvent(r);
                if (r.sequence !== offset + i + 1) throw new Error(fwText("Invalid history sequence"));
            } else if (kind === "files") {
                if (typeof r?.displayPath !== "string" || !decimal(r.logicalBytes)) throw new Error(fwText("Invalid scanned file"));
            } else {
                validateRecord(r);
                if (seen.has(r.id)) throw new Error(fwText("Duplicate Passport ID"));
                seen.add(r.id);
            }
            return r;
        });
    }
    function createSession(invoke, directory) {
        let state = Object.freeze({busy:false, selected:null, message:"", revision:0});
        const listeners = new Set();
        function publish(next) { state = Object.freeze(next); for (const fn of listeners) fn(state); }
        async function run(fn, mutation = false) {
            if (state.busy) return null;
            publish({...state,busy:true,message:fwText("Working…")});
            try {
                const result = await fn();
                publish({...state,busy:false,selected:result.selected === undefined ? state.selected : result.selected,
                    revision:state.revision+(mutation?1:0),message:result.message || fwText("Ready.")});
                return result.value;
            } catch(e) {
                publish({...state,busy:false,revision:state.revision+(mutation?1:0),message:errorText(e)+(mutation?fwText(" Refresh records to confirm the result."):"")});
                return null;
            }
        }
        function currentFile(ref) {
            const d = directory.snapshot();
            return !!ref && !!d.report && d.phase === "ready" && d.report.jobId === d.jobId && d.report === ref.report && d.jobId === ref.jobId && index(ref.fileIndex) && ref.fileIndex < d.report.fileCount;
        }
        async function files(offset) {
            const d = directory.snapshot();
            if (!index(offset) || d.phase !== "ready" || !d.report || offset >= d.report.fileCount && offset !== 0) return null;
            return run(async()=>{
                const rows = validatePage(await invoke("storage_file_page",{jobId:d.jobId,offset,limit:PAGE}),offset,"files");
                if (directory.snapshot().report !== d.report || directory.snapshot().phase !== "ready") throw new Error(fwText("Directory report changed"));
                if(rows.length !== Math.min(PAGE,Math.max(0,d.report.fileCount-offset))) throw new Error(fwText("Unexpected scanned file count"));
                return {value:rows.map((r,i)=>Object.freeze({...r,report:d.report,jobId:d.jobId,fileIndex:offset+i}))};
            });
        }
        async function records(offset) {
            if (!index(offset)) return null;
            return run(async()=>({value:validatePage(await invoke("storage_passport_page",{offset,limit:PAGE}),offset,"records")}));
        }
        async function select(id) {
            if (!validId(id)) return null;
            return run(async()=>{const r=validateRecord(await invoke("storage_passport_get",{passportId:id}),id);return {selected:r,value:r};});
        }
        async function change(kind,ref,id) {
            if (!currentFile(ref) || !["track","refresh","associate"].includes(kind) || (kind!=="track" && (!validId(id) || state.selected?.id!==id))) return null;
            const args={directoryJobId:ref.jobId,fileIndex:ref.fileIndex};
            if(kind==="refresh")args.passportId=id;
            if(kind==="associate")args.sourceId=id;
            return run(async()=>{
                const r=validateRecord(await invoke(`storage_passport_${kind}`,args),kind==="refresh"?id:undefined);
                if(kind==="associate" && r.associatedSource!==id || kind==="track" && r.associatedSource!==null)throw new Error(fwText("Unexpected Passport relationship"));
                return {selected:r,value:r,message:fwText("Passport observation recorded. No file was moved or deleted.")};
            },true);
        }
        async function history(id,offset) {
            if(!validId(id)||state.selected?.id!==id||!index(offset))return null;
            return run(async()=>({value:validatePage(await invoke("storage_passport_history",{passportId:id,offset,limit:PAGE}),offset,"history")}));
        }
        async function exportRecord(id) {
            if(!validId(id)||state.selected?.id!==id)return null;
            return run(async()=>{const value=await invoke("storage_passport_export",{passportId:id});if(typeof value!=="string"||value.length>16*1024*1024)throw new Error(fwText("Invalid Passport export"));JSON.parse(value);return {value,message:fwText("JSON export ready. It contains private file information.")};});
        }
        async function remove(id,confirmed) {
            if(confirmed!==true||!validId(id)||state.selected?.id!==id)return null;
            return run(async()=>{if(await invoke("storage_passport_delete",{passportId:id,confirmed:true})!==true)throw new Error(fwText("Passport was not removed"));return {selected:null,value:true,message:fwText("Passport record removed. Files were not deleted.")};},true);
        }
        async function clearAll(confirmed) {
            if(confirmed!==true)return null;
            return run(async()=>{const response=await invoke("storage_passport_clear_all",{confirmed:true});if(response!==null&&response!==undefined)throw new Error(fwText("Unexpected Passport clear response"));return {selected:null,value:true,message:fwText("All Passport records removed. Files were not deleted.")};},true);
        }
        return Object.freeze({files,records,select,change,history,exportRecord,remove,clearAll,currentFile,snapshot:()=>state,subscribe(fn){listeners.add(fn);return()=>listeners.delete(fn);}});
    }
    const session=createSession((cmd,args)=>window.__TAURI__.core.invoke(cmd,args),disk.session);
    globalThis.FileWorksStoragePassport=Object.freeze({createSession,validateRecord,validateEvent,validatePage,session});
    if(typeof document==="undefined")return;
    function el(tag,cls,text){const n=document.createElement(tag);if(cls)n.className=cls;if(text!==undefined)n.textContent=text;return n;}
    function btn(text,fn){const n=el("button","",text);n.type="button";n.addEventListener("click",fn);return n;}
    function block(title){const n=el("section","fw-disk-block");n.append(el("h3","",title));return n;}
    function time(s){const d=new Date(Number(s)*1000);return Number.isNaN(d.getTime())?s:d.toLocaleString(globalThis.fileWorksLocale);}
    function observation(e){const o=e.observation,n=el("div","fw-passport-observation");n.append(el("strong","",fwText("Observation {} · {}", (e.sequence), (time(e.observedAt)))),el("p","fw-disk-path",o.displayPath),el("p","fw-disk-note",fwText("{} logical · {} · {} · Hidden: {} · Read-only: {}", (disk.formatBytes(o.logicalBytes)), (o.allocatedBytes===null?fwText("Allocated size unavailable"):disk.formatBytes(o.allocatedBytes)+fwText(" allocated")), (o.category), (o.hidden?"yes":"no"), (o.readonly?"yes":"no"))),el("p","fw-disk-path",`BLAKE3: ${o.blake3}`),el("p","fw-disk-note",e.initial?fwText("Initial observation"):[e.pathChanged&&fwText("Path changed"),e.contentChanged&&fwText("Content changed"),e.metadataChanged&&fwText("Metadata changed")].filter(Boolean).join(" · ")||fwText("No recorded change")));return n;}
    function render(body){
        if(!window.__TAURI__?.core?.invoke){body.append(el("p","fw-storage-notice",fwText("File Passport requires the desktop application. No operation has been started.")));return;}
        let disposed=false,recordOffset=0,fileOffset=0,historyOffset=0,recordRows=[],historyRows=[],file=null,exported=null;
        const records=block(fwText("Stored Passports")),files=block(fwText("Choose a scanned file")),details=block(fwText("Passport details"));
        const status=el("p","fw-disk-status");status.setAttribute("role","status");
        const recordList=el("div","fw-disk-list"),fileList=el("div","fw-disk-list"),historyList=el("div","fw-disk-list"),detail=el("div","fw-passport-observation"),fileInfo=el("p","fw-disk-path",fwText("No file selected.")),exportBox=el("textarea","fw-passport-export");exportBox.readOnly=true;exportBox.setAttribute("aria-label",fwText("Passport JSON export"));exportBox.hidden=true;
        function bar(...buttons){const n=el("div","fw-disk-actions");n.append(...buttons);return n;}
        const rPrev=btn(fwText("Previous Passports"),()=>loadRecords(recordOffset-PAGE)),rNext=btn(fwText("Next Passports"),()=>loadRecords(recordOffset+PAGE)),reload=btn(fwText("Refresh Passports"),()=>loadRecords(recordOffset)),clear=btn(fwText("Remove all Passport records"),async()=>{if(window.confirm(fwText("Remove all Passport records and observation history? This does not delete files."))){if(await session.clearAll(true)){resetDetail();await loadRecords(0);}}});
        const fPrev=btn(fwText("Previous scanned files"),()=>loadFiles(fileOffset-PAGE)),fNext=btn(fwText("Next scanned files"),()=>loadFiles(fileOffset+PAGE)),fReload=btn(fwText("Load scanned files"),()=>loadFiles(0));
        const track=btn(fwText("Track selected file"),()=>mutate("track")),refresh=btn(fwText("Refresh Passport from selected file"),()=>mutate("refresh")),associate=btn(fwText("Associate selected file as copy"),()=>mutate("associate"));
        const hPrev=btn(fwText("Previous observations"),()=>loadHistory(historyOffset-PAGE)),hNext=btn(fwText("Next observations"),()=>loadHistory(historyOffset+PAGE)),hReload=btn(fwText("Load observation history"),()=>loadHistory(0));
        const exp=btn(fwText("Export Passport JSON"),async()=>{const id=session.snapshot().selected?.id,v=await session.exportRecord(id);if(!disposed&&v!==null&&session.snapshot().selected?.id===id){exported=v;exportBox.value=v;exportBox.hidden=false;}});
        const remove=btn(fwText("Remove Passport record"),async()=>{const id=session.snapshot().selected?.id;if(window.confirm(fwText("Remove this Passport record and its history? The file itself will not be deleted."))){if(await session.remove(id,true)){resetDetail();await loadRecords(0);}}});
        records.append(bar(reload,rPrev,rNext,clear),recordList);
        files.append(el("p","fw-disk-note",fwText("Choose a file from the current directory report. Refresh requires the same file identity; association requires an independent matching copy. The backend rechecks the file.")),bar(btn(fwText("Open Disk Analyzer"),()=>FileWorksStorageStudio.controller().open("disk")),fReload,fPrev,fNext),fileList,fileInfo,bar(track,refresh,associate));
        details.append(el("p","fw-disk-note",fwText("Historical observations only. Recorded paths and hashes do not prove current availability or ancestry.")),detail,bar(exp,remove),exportBox,el("h4","",fwText("Observation history")),bar(hReload,hPrev,hNext),historyList);
        body.append(status,records,files,details);
        function resetDetail(){if(disposed)return;historyRows=[];historyOffset=0;historyList.replaceChildren();exported=null;exportBox.value="";exportBox.hidden=true;sync();}
        async function loadRecords(at){if(disposed)return;const result=await session.records(at);if(disposed||result===null)return;recordOffset=at;recordRows=result;recordList.replaceChildren();if(!result.length)recordList.append(el("p","fw-disk-note",fwText("No records on this page.")));for(const r of result){const row=el("div","fw-disk-row");row.append(el("span","fw-disk-path",r.latest.observation.displayPath),btn(fwText("Open Passport {}", (r.id)),async()=>{if(await session.select(r.id)){resetDetail();await loadHistory(0);}}));recordList.append(row);}sync();}
        async function loadFiles(at){if(disposed)return;const result=await session.files(at);if(disposed||result===null||result.some(r=>!session.currentFile(r)))return;fileOffset=at;file=null;fileList.replaceChildren();for(const r of result){const row=el("div","fw-disk-row");row.append(el("span","fw-disk-path",`${r.displayPath} · ${disk.formatBytes(r.logicalBytes)}`),btn(fwText("Select file {}", (r.fileIndex+1)),()=>{if(session.currentFile(r)){file=r;sync();}}));fileList.append(row);}sync();}
        async function loadHistory(at){if(disposed)return;const id=session.snapshot().selected?.id,result=await session.history(id,at);if(disposed||result===null||session.snapshot().selected?.id!==id)return;historyOffset=at;historyRows=result;historyList.replaceChildren(...result.map(observation));if(!result.length)historyList.append(el("p","fw-disk-note",fwText("No observations on this page.")));sync();}
        async function mutate(kind){if(!file)return;const id=session.snapshot().selected?.id;if(kind!=="track"&&!window.confirm(kind==="refresh"?fwText("Refresh the selected Passport using this scanned file?"):fwText("Record the selected file as an independent matching copy of this Passport?")))return;if(await session.change(kind,file,id)){resetDetail();await loadRecords(0);await loadHistory(0);}}
        function sync(){if(disposed)return;const s=session.snapshot(),d=disk.session.snapshot(),ready=d.phase==="ready"&&!!d.report;status.textContent=s.message;for(const b of [...recordList.querySelectorAll("button"),...fileList.querySelectorAll("button")])b.disabled=s.busy;
            rPrev.disabled=s.busy||recordOffset===0;rNext.disabled=s.busy||recordRows.length<PAGE;reload.disabled=clear.disabled=s.busy;
            fReload.disabled=s.busy||!ready;fPrev.disabled=s.busy||!ready||fileOffset===0;fNext.disabled=s.busy||!ready||fileOffset+PAGE>=d.report?.fileCount;
            if(file&&!session.currentFile(file))file=null;fileInfo.textContent=file?fwText("Selected file: {}", (file.displayPath)):fwText("No file selected.");
            track.disabled=s.busy||!file;refresh.disabled=associate.disabled=s.busy||!file||!s.selected;
            hReload.disabled=exp.disabled=remove.disabled=s.busy||!s.selected;hPrev.disabled=hReload.disabled||historyOffset===0;hNext.disabled=hReload.disabled||historyRows.length<PAGE;
            detail.replaceChildren();if(s.selected){detail.append(el("p","fw-disk-path",fwText("Passport ID: {}", (s.selected.id))),el("p","fw-disk-note",s.selected.associatedSource?fwText("Associated source: {}", (s.selected.associatedSource)):fwText("No recorded source association")),observation(s.selected.latest));}else detail.append(el("p","fw-disk-note",fwText("Select a Passport to inspect its observations.")));
            if(!s.selected&&exported!==null){exported=null;exportBox.value="";exportBox.hidden=true;}
        }
        const unsub=session.subscribe(sync),unsubDir=disk.session.subscribe(()=>{file=null;fileOffset=0;fileList.replaceChildren();sync();});sync();void loadRecords(0);
        return()=>{disposed=true;unsub();unsubDir();};
    }
    globalThis.FileWorksStorageStudio.registerPanel("passport",render);
})();
