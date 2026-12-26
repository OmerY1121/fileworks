var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";
    const disk = globalThis.FileWorksStorageDisk;
    const PAGE_SIZE = 50, MAX_PREVIEW = 512;
    const index = n => Number.isSafeInteger(n) && n >= 0;
    const positive = n => index(n) && n > 0;
    const bytes = n => typeof n === "string" && /^\d{1,39}$/.test(n);
    const side = n => n === null || n === "First" || n === "Second";
    const similarity = r => index(r.distance) && r.distance <= 63 && typeof r.hashSimilarityPercent === "number" && Math.abs(r.hashSimilarityPercent - (1-r.distance/63)*100) < 1e-6;
    const errorText = e => fwText(String(e?.message || e));
    let sequence = 0;
    const nextId = () => `photos-${Date.now()}-${++sequence}-${Array.from(crypto.getRandomValues(new Uint8Array(16)), b=>b.toString(16).padStart(2,"0")).join("")}`;
    function validateSummary(r, id) {
        if (r?.jobId !== id || typeof r.complete !== "boolean" || typeof r.scanComplete !== "boolean" || typeof r.photoLimitReached !== "boolean" || typeof r.scanCompletion !== "string" || typeof r.searchStop !== "string" || !index(r.photoCount) || !index(r.matchCount) || r.exactDuplicatesGuaranteed !== false || r.automaticDeletionAllowed !== false) throw new Error(fwText("Invalid photo report"));
        return Object.freeze({...r});
    }
    function validatePage(kind, rows, offset, report) {
        const total = kind === "photo" ? report.photoCount : report.matchCount;
        if (!["photo","match"].includes(kind) || !index(offset) || offset > total || !Array.isArray(rows) || rows.length !== Math.min(PAGE_SIZE,total-offset)) throw new Error(fwText("Invalid photo page"));
        if (!rows.every((r,i)=>r && (kind === "photo" ? r.photoIndex===offset+i && typeof r.displayPath==="string" && (r.path===null || typeof r.path==="string") && positive(r.width) && positive(r.height) && bytes(r.logicalBytes) && typeof r.format==="string" : r.matchIndex===offset+i && index(r.firstPhotoIndex) && index(r.secondPhotoIndex) && r.firstPhotoIndex<report.photoCount && r.secondPhotoIndex<report.photoCount && r.firstPhotoIndex!==r.secondPhotoIndex && similarity(r)))) throw new Error(fwText("Invalid photo page"));
        return rows.map(r=>Object.freeze({...r}));
    }
    function validateComparison(r, match, report) {
        function validSide(s) {
            const p=s?.preview;
            return s && typeof s.displayPath==="string" && positive(s.width) && positive(s.height) && bytes(s.logicalBytes) && bytes(s.resolutionPixels) && BigInt(s.resolutionPixels)===BigInt(s.width)*BigInt(s.height) && typeof s.format==="string" && p?.format==="RGBA8" && positive(p.width) && positive(p.height) && p.width<=Math.min(MAX_PREVIEW,s.width) && p.height<=Math.min(MAX_PREVIEW,s.height) && p.byteLength===p.width*p.height*4;
        }
        if (!r || typeof r.comparisonId!=="string" || !/^\d{1,20}$/.test(r.comparisonId) || r.matchIndex!==match || !similarity(r) || r.sourceReportComplete!==report.complete || !validSide(r.first) || !validSide(r.second) || !side(r.recommendedKeep) || r.selectedKeep!==null || r.recommendationBasis!=="ResolutionOnly" || r.originalityGuaranteed!==false || r.automaticDeletionAllowed!==false) throw new Error(fwText("Invalid photo comparison"));
        return Object.freeze({...r,first:Object.freeze({...r.first,preview:Object.freeze({...r.first.preview})}),second:Object.freeze({...r.second,preview:Object.freeze({...r.second.preview})})});
    }
    function previewBytes(raw, metadata) {
        const length=metadata.byteLength;
        if (!positive(length) || length>MAX_PREVIEW*MAX_PREVIEW*4) throw new Error(fwText("Invalid preview size"));
        let data;
        if (raw instanceof ArrayBuffer) data=new Uint8Array(raw);
        else if (raw instanceof Uint8Array || raw instanceof Uint8ClampedArray) data=raw;
        else if (Array.isArray(raw) && raw.length===length && raw.every(n=>Number.isInteger(n)&&n>=0&&n<=255)) data=raw;
        if (!data || data.length!==length) throw new Error(fwText("Invalid preview bytes"));
        return new Uint8ClampedArray(data);
    }
    function createSession(invoke, directory, idFactory=nextId) {
        const listeners=new Set();
        let state=Object.freeze({phase:"idle",directoryJobId:null,jobId:null,report:null,comparison:null,operation:null,message:""});
        let observed;
        const publish=next=>{state=Object.freeze(next);for(const fn of listeners)fn(state);};
        function sync(d) {
            const id=d.phase==="ready"?d.jobId:null;
            if(observed===d.report && state.directoryJobId===id) return;
            observed=d.report;
            publish({phase:"idle",directoryJobId:id,jobId:null,report:null,comparison:null,operation:null,message:id?fwText("Ready to find similar photos."):fwText("Start a directory scan in Disk Analyzer first.")});
        }
        directory.subscribe(sync);sync(directory.snapshot());
        const current=(job,dir)=>state.jobId===job&&state.directoryJobId===dir;
        const args=()=>({jobId:state.jobId,directoryJobId:state.directoryJobId});
        async function scan(){
            if(!state.directoryJobId||state.operation||!["idle","ready"].includes(state.phase))return false;
            const job=idFactory(),dir=state.directoryJobId;
            publish({...state,phase:"scanning",jobId:job,report:null,comparison:null,message:fwText("Scanning similar photos…")});
            try{
                const r=validateSummary(await invoke("storage_scan_similar_photos",{jobId:job,directoryJobId:dir}),job);
                if(!current(job,dir))return false;
                publish({...state,phase:"ready",report:r,message:r.complete?fwText("Photo scan completed."):fwText("Incomplete photo scan. Matches are partial.")});return true;
            }catch(e){if(current(job,dir))publish({...state,phase:"idle",jobId:null,message:errorText(e)});return false;}
        }
        async function cancel(){
            if(state.phase!=="scanning")return false;
            const {jobId:job,directoryJobId:dir}=state;
            publish({...state,phase:"cancelling",message:fwText("Requesting cancellation…")});
            try{const accepted=await invoke("storage_cancel_photo_scan",{jobId:job});if(current(job,dir)&&state.phase==="cancelling")publish({...state,phase:accepted===true?"cancelling":"scanning",message:accepted===true?fwText("Cancellation requested; waiting for scan to stop."):fwText("Cancellation not accepted; waiting for scan result.")});return accepted===true;}
            catch(e){if(current(job,dir)&&state.phase==="cancelling")publish({...state,phase:"scanning",message:errorText(e)});return false;}
        }
        async function clear(){
            if(state.phase!=="ready"||state.operation)return false;
            const previous=state,{jobId:job,directoryJobId:dir}=state;
            publish({...state,phase:"clearing",message:fwText("Clearing photo report…")});
            try{if(await invoke("storage_clear_photo_scan",{jobId:job})!==true)throw new Error(fwText("Photo report was not cleared"));if(!current(job,dir))return false;publish({...state,phase:"idle",jobId:null,report:null,comparison:null,message:fwText("Photo report cleared.")});return true;}
            catch(e){if(current(job,dir))publish({...previous,message:errorText(e)});return false;}
        }
        async function page(kind,report,offset){
            if(state.phase!=="ready"||state.report!==report||!["photo","match"].includes(kind)||!index(offset)||offset%PAGE_SIZE||offset>(kind==="photo"?report.photoCount:report.matchCount))throw new Error(fwText("Photo report or page unavailable"));
            const a=args();const rows=await invoke(kind==="photo"?"storage_photo_page":"storage_photo_match_page",{...a,offset,limit:PAGE_SIZE});
            if(state.report!==report||state.phase!=="ready")throw new Error(fwText("Photo report changed"));return validatePage(kind,rows,offset,report);
        }
        async function open(report,match){
            if(state.phase!=="ready"||state.report!==report||state.operation||!index(match)||match>=report.matchCount)return false;
            const a=args();let id=null;
            publish({...state,operation:"opening",comparison:null,message:fwText("Preparing comparison…")});
            try{
                const raw=await invoke("storage_open_photo_comparison",{...a,matchIndex:match});
                if(typeof raw?.comparisonId==="string"&&/^\d{1,20}$/.test(raw.comparisonId))id=raw.comparisonId;
                if(state.report!==report)throw new Error(fwText("Photo report changed"));
                const data=validateComparison(raw,match,report);
                const first=previewBytes(await invoke("storage_photo_preview",{...a,comparisonId:id,side:"First"}),data.first.preview);
                if(state.report!==report)throw new Error(fwText("Photo report changed"));
                const second=previewBytes(await invoke("storage_photo_preview",{...a,comparisonId:id,side:"Second"}),data.second.preview);
                if(state.report!==report)throw new Error(fwText("Photo report changed"));
                publish({...state,operation:null,comparison:Object.freeze({data,first,second}),message:fwText("Comparison ready. No deletion is authorized.")});return true;
            }catch(e){
                if(id)try{await invoke("storage_close_photo_comparison",{...a,comparisonId:id});}catch{/* stale report or backend unavailable */}
                if(state.report===report)publish({...state,operation:null,comparison:null,message:errorText(e)});return false;
            }
        }
        async function select(choice){
            if(state.phase!=="ready"||!state.comparison||state.operation||!side(choice))return false;
            const old=state.comparison,a={...args(),comparisonId:old.data.comparisonId};
            publish({...state,operation:"selecting"});
            try{const r=await invoke("storage_select_photo",{...a,side:choice});if(state.comparison!==old)return false;if(r?.comparisonId!==a.comparisonId||r.selectedKeep!==choice||r.automaticDeletionAllowed!==false)throw new Error(fwText("Invalid selection response"));publish({...state,operation:null,comparison:Object.freeze({...old,data:Object.freeze({...old.data,selectedKeep:choice})}),message:fwText("Preference updated. No files were modified.")});return true;}
            catch(e){if(state.comparison===old)publish({...state,operation:null,message:errorText(e)});return false;}
        }
        async function close(){
            if(state.phase!=="ready"||!state.comparison||state.operation)return false;
            const old=state.comparison,a={...args(),comparisonId:old.data.comparisonId};publish({...state,operation:"closing"});
            try{if(await invoke("storage_close_photo_comparison",a)!==true)throw new Error(fwText("Comparison was not closed"));if(state.comparison!==old)return false;publish({...state,operation:null,comparison:null,message:fwText("Comparison closed.")});return true;}
            catch(e){if(state.comparison===old)publish({...state,operation:null,message:errorText(e)});return false;}
        }
        return Object.freeze({scan,cancel,clear,page,open,select,close,snapshot:()=>state,subscribe(fn){listeners.add(fn);return()=>listeners.delete(fn);}});
    }
    const session=createSession((command,args)=>window.__TAURI__.core.invoke(command,args),disk.session);
    globalThis.FileWorksStoragePhotos=Object.freeze({createSession,validateSummary,validatePage,validateComparison,previewBytes,session});
    if(typeof document==="undefined")return;
    function el(tag,cls,text){const n=document.createElement(tag);if(cls)n.className=cls;if(text!==undefined)n.textContent=text;return n;}
    function btn(text,fn){const n=el("button","",text);n.type="button";n.addEventListener("click",fn);return n;}
    function block(title){const n=el("section","fw-disk-block");n.append(el("h3","",title));return n;}
    function render(body){
        if(!window.__TAURI__?.core?.invoke){body.append(el("p","fw-storage-notice",fwText("Similar Photos requires the desktop application. No operation has been started.")));return;}
        let disposed=false,version=0,kind="match",offset=0,lastReport=null,pageBusy=false;
        const scanBlock=block(fwText("Similar photo scan")), actions=el("div","fw-disk-actions"), status=el("p","fw-disk-status"), summary=el("p","fw-disk-note");status.setAttribute("role","status");
        const start=btn(fwText("Find similar photos"),()=>session.scan()), cancel=btn(fwText("Cancel photo scan"),()=>session.cancel()), clear=btn(fwText("Clear photo report"),()=>session.clear());
        actions.append(btn(fwText("Open Disk Analyzer"),()=>FileWorksStorageStudio.controller().open("disk")),start,cancel,clear);
        scanBlock.append(el("p","fw-disk-note",fwText("Perceptual hash similarity is not proof of identical content. No automatic deletion is allowed.")),actions,status,summary);
        const list=block(fwText("Photo results")), nav=el("div","fw-disk-actions"), rows=el("div","fw-disk-list"), pageStatus=el("p","fw-disk-status");pageStatus.setAttribute("role","status");
        const matches=btn(fwText("Matches"),()=>{kind="match";load(0);}), photos=btn(fwText("Photos"),()=>{kind="photo";load(0);}),prev=btn(fwText("Previous page"),()=>load(offset-PAGE_SIZE)),next=btn(fwText("Next page"),()=>load(offset+PAGE_SIZE));
        const retry=btn(fwText("Refresh results"),()=>load(offset));
        nav.append(matches,photos,prev,next,retry);list.append(nav,pageStatus,rows);
        const comparison=block(fwText("Photo comparison"));body.append(scanBlock,list,comparison);
        function controls(s){const busy=s.operation!==null;start.disabled=!s.directoryJobId||busy||!["idle","ready"].includes(s.phase);cancel.disabled=s.phase!=="scanning";clear.disabled=s.phase!=="ready"||busy;list.hidden=s.phase!=="ready";const total=s.report?(kind==="match"?s.report.matchCount:s.report.photoCount):0;prev.disabled=pageBusy||offset===0||busy;next.disabled=pageBusy||offset+PAGE_SIZE>=total||busy;matches.disabled=pageBusy||busy;photos.disabled=pageBusy||busy;retry.disabled=pageBusy||busy;matches.setAttribute("aria-pressed",String(kind==="match"));photos.setAttribute("aria-pressed",String(kind==="photo"));for(const b of rows.querySelectorAll("button"))b.disabled=busy;}
        async function load(at){const s=session.snapshot(),r=s.report;if(disposed||s.phase!=="ready"||!r||s.operation)return;const request=++version,mode=kind;offset=at;pageBusy=true;rows.replaceChildren();pageStatus.textContent=fwText("Loading…");controls(s);
            try{const result=await session.page(mode,r,at);if(disposed||request!==version||session.snapshot().report!==r)return;const total=mode==="match"?r.matchCount:r.photoCount;pageStatus.textContent=total?fwText("{}–{} of {}", (at+1), (at+result.length), (total)):fwText("No results.");for(const item of result){const row=el("div","fw-disk-row");if(mode==="match"){row.append(el("span","",fwText("Match {} · Photos {} and {} · {}% hash similarity", (item.matchIndex+1), (item.firstPhotoIndex+1), (item.secondPhotoIndex+1), (item.hashSimilarityPercent.toFixed(1)))),btn(fwText("Compare match {}", (item.matchIndex+1)),()=>session.open(r,item.matchIndex)));}else{row.append(el("span","fw-disk-path",item.displayPath),el("span","fw-disk-note",`${item.width} × ${item.height} · ${item.format} · ${disk.formatBytes(item.logicalBytes)}`));}rows.append(row);}}
            catch(e){if(!disposed&&request===version)pageStatus.textContent=errorText(e);}finally{if(!disposed&&request===version){pageBusy=false;controls(session.snapshot());}}}
        let drawn=null;
        function draw(s){
            const c=s.comparison;comparison.hidden=!c&&s.operation!=="opening";
            if(!c){drawn=null;comparison.replaceChildren(el("h3","",fwText("Photo comparison")));if(s.operation==="opening")comparison.append(el("p","fw-disk-note",fwText("Loading previews…")));return;}
            // Preserve canvases and focus on preference changes; repaint only for a new comparison.
            if(drawn!==c.data.comparisonId){drawn=c.data.comparisonId;comparison.replaceChildren(el("h3","",fwText("Photo comparison")),el("p","fw-disk-note",fwText("{}% hash similarity · Resolution-only recommendation; originality is not guaranteed.{}", (c.data.hashSimilarityPercent.toFixed(1)), (c.data.sourceReportComplete?"":fwText(" Source report is incomplete.")))));const grid=el("div","fw-photo-grid");for(const [key,label] of [["first","First"],["second","Second"]]){const data=c.data[key],card=el("div","fw-photo-side"),canvas=el("canvas");canvas.width=data.preview.width;canvas.height=data.preview.height;canvas.setAttribute("role","img");canvas.setAttribute("aria-label",fwText("{} photo preview", fwText(label)));const context=canvas.getContext("2d");if(context)context.putImageData(new ImageData(c[key],canvas.width,canvas.height),0,0);card.append(el("h4","",fwText("{} photo", fwText(label))),canvas,el("p","fw-disk-path",data.displayPath),el("p","fw-disk-note",`${data.width} × ${data.height} · ${data.format} · ${disk.formatBytes(data.logicalBytes)}`),btn(fwText("Prefer {} photo", fwText(label.toLowerCase())),()=>session.select(label)));grid.append(card);}comparison.append(grid,el("p","fw-disk-note",c.data.recommendedKeep?fwText("Resolution suggestion: {} photo.", fwText(c.data.recommendedKeep)):fwText("No resolution preference.")),el("p","fw-disk-note fw-photo-selection"),el("p","fw-disk-note",fwText("Preference only. Neither photo is marked for cleanup.")));const buttons=el("div","fw-disk-actions");buttons.append(btn(fwText("Clear preference"),()=>session.select(null)),btn(fwText("Close comparison"),()=>session.close()));comparison.append(buttons);}
            comparison.querySelector(".fw-photo-selection").textContent=c.data.selectedKeep?fwText("Selected preference: {} photo.", fwText(c.data.selectedKeep)):fwText("No preference selected.");
            for(const b of comparison.querySelectorAll("button")){b.disabled=s.operation!==null;if(b.textContent.startsWith(fwText("Prefer ")))b.setAttribute("aria-pressed",String(b.textContent===fwText("Prefer {} photo",fwText(c.data.selectedKeep?.toLowerCase() || ""))));}
        }
        function sync(s){if(disposed)return;status.textContent=s.message;summary.textContent=s.report?fwText("{} photos · {} matches{}", (s.report.photoCount), (s.report.matchCount), (s.report.complete?"":fwText(" · Partial results"))):"";if(lastReport!==s.report){lastReport=s.report;version++;pageBusy=false;rows.replaceChildren();pageStatus.textContent="";offset=0;if(s.report&&s.phase==="ready")load(0);}controls(s);draw(s);}
        const unsubscribe=session.subscribe(sync);sync(session.snapshot());return()=>{disposed=true;version++;unsubscribe();};
    }
    FileWorksStorageStudio.registerPanel("photos",render);
})();
