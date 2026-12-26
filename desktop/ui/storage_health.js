var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";
    const disk = globalThis.FileWorksStorageDisk, duplicates = globalThis.FileWorksStorageDuplicates;
    const PAGE = 50;
    const levels = ["low", "needs_attention", "good"];
    const reasons = new Set(["not_requested", "invalid_capacity", "quota_ambiguous", "incomplete_inventory", "empty_inventory", "scope_mismatch", "inconsistent_inventory"]);
    const labels = {
        review_low_capacity: fwText("Review low available capacity"),
        review_available_space: fwText("Review available space"),
        capacity_adequate: fwText("Available capacity is adequate"),
        review_exact_duplicates: fwText("Review exact duplicates"),
        no_known_redundancy: fwText("No known exact duplicate redundancy"),
        capacity_assessment_unavailable: fwText("Capacity assessment unavailable"),
        duplicate_assessment_unavailable: fwText("Duplicate assessment unavailable")
    };
    const priorities = {review_low_capacity:"high",review_available_space:"medium",review_exact_duplicates:"medium"};
    const uint = n => Number.isSafeInteger(n) && n >= 0;
    const bytes = n => typeof n === "string" && /^\d{1,39}$/.test(n) && BigInt(n) < (1n<<128n);
    const pct = n => Number.isFinite(n) && n >= 0 && n <= 100;
    const exact = (o, keys) => o && typeof o === "object" && !Array.isArray(o) && Object.keys(o).length === keys.length && keys.every(k => Object.hasOwn(o,k));
    function fail() { throw Error(fwText("Invalid storage health response")); }
    function validateSection(s, kind, requested) {
        if (s?.available === false) {
            if (!exact(s,["available","reason"]) || !reasons.has(s.reason) || (s.reason === "not_requested") === requested) fail();
            return Object.freeze({...s});
        }
        if (!requested || s?.available !== true || !uint(s.score) || s.score > 100 || s.level !== levels[s.score < 50 ? 0 : s.score < 80 ? 1 : 2]) fail();
        if (kind === "capacity") {
            if (!exact(s,["available","score","level","total_bytes","available_bytes","available_percent","scope"]) || !bytes(s.total_bytes) || !bytes(s.available_bytes) || BigInt(s.total_bytes) === 0n || BigInt(s.available_bytes) > BigInt(s.total_bytes) || !pct(s.available_percent) || !["filesystem","caller_may_be_quota_limited"].includes(s.scope)) fail();
        } else if (!exact(s,["available","score","level","scope","inventory_logical_bytes","redundant_logical_bytes","redundant_percent","duplicate_groups"]) || s.scope !== "directory_inventory" || !bytes(s.inventory_logical_bytes) || !bytes(s.redundant_logical_bytes) || BigInt(s.inventory_logical_bytes) === 0n || BigInt(s.redundant_logical_bytes) > BigInt(s.inventory_logical_bytes) || !pct(s.redundant_percent) || !uint(s.duplicate_groups)) fail();
        return Object.freeze({...s});
    }
    function expectedRecommendations(c,d) {
        const out=[];
        if(c.available) out.push(c.level==="low"?"review_low_capacity":c.available_percent<20?"review_available_space":"capacity_adequate");
        else if(c.reason!=="not_requested") out.push("capacity_assessment_unavailable");
        if(d.available) out.push(BigInt(d.redundant_logical_bytes)>0n?"review_exact_duplicates":"no_known_redundancy");
        else if(d.reason!=="not_requested") out.push("duplicate_assessment_unavailable");
        return out;
    }
    function validateReport(r, request) {
        if (!exact(r,["schema_version","report_type","capacity","duplicates","recommendations","privacy","limitations"]) || r.schema_version!==1 || r.report_type!=="fileworks_storage_assessment" || !exact(r.privacy,["includes_file_paths","includes_file_hashes"]) || r.privacy.includes_file_paths!==false || r.privacy.includes_file_hashes!==false || !exact(r.limitations,["hardware_health_assessment","guaranteed_physical_savings","cleanup_authorization","assessment_scopes_are_independent"]) || r.limitations.hardware_health_assessment!==false || r.limitations.guaranteed_physical_savings!==false || r.limitations.cleanup_authorization!==false || r.limitations.assessment_scopes_are_independent!==true) fail();
        const capacity=validateSection(r.capacity,"capacity",!!request.volume), duplicates=validateSection(r.duplicates,"duplicates",!!request.duplicates);
        const expected=expectedRecommendations(capacity,duplicates);
        if(!Array.isArray(r.recommendations)||r.recommendations.length!==expected.length||expected.some((k,i)=>r.recommendations[i]!==k)) fail();
        return Object.freeze({...r,capacity,duplicates,recommendations:Object.freeze(expected),privacy:Object.freeze({...r.privacy}),limitations:Object.freeze({...r.limitations})});
    }
    function validateAdvice(a,request) {
        if(!exact(a,["report","prioritized_recommendations","advisory_only","cleanup_authorization"])||a.advisory_only!==true||a.cleanup_authorization!==false) fail();
        const report=validateReport(a.report,request), rows=a.prioritized_recommendations;
        if(!Array.isArray(rows)||rows.length!==report.recommendations.length||rows.some((r,i)=>!exact(r,["kind","priority","automatic_action"])||r.kind!==report.recommendations[i]||r.priority!==(priorities[r.kind]||"information")||r.automatic_action!==false)) fail();
        return Object.freeze({report,prioritized_recommendations:Object.freeze(rows.map(r=>Object.freeze({...r}))),advisory_only:true,cleanup_authorization:false});
    }
    function validateVolumePage(p,offset) {
        if(p?.offset!==offset||!uint(p.total)||!Array.isArray(p.volumes)||p.volumes.length!==Math.min(PAGE,Math.max(0,p.total-offset))) throw Error(fwText("Invalid volume page"));
        const volumes=p.volumes.map(v=>{
            if(!v||typeof v.displayRoot!=="string"||typeof v.kind!=="string"||typeof v.probeSupported!=="boolean"||!(v.root===null||typeof v.root==="string")||!(v.mountId===null||v.mountId===undefined||typeof v.mountId==="string"&&/^\d{1,20}$/.test(v.mountId)&&BigInt(v.mountId)<(1n<<64n))||v.probeSupported&&(typeof v.root!=="string"||!v.root.trim()||v.root.includes("\0")||v.kind==="Network"||v.kind==="Optical")) throw Error(fwText("Invalid volume descriptor"));
            return Object.freeze({...v,mountId:v.mountId??null});
        });
        return Object.freeze({offset,total:p.total,volumes:Object.freeze(volumes)});
    }
    function createSession(invoke,dir,dup) {
        let state=Object.freeze({phase:"idle",page:null,volume:null,includeDuplicates:false,result:null,exportText:null,message:""});
        let active=null, revision=0;
        const listeners=new Set();
        const publish=next=>{state=Object.freeze(next);for(const fn of listeners)fn(state);};
        const duplicateRequest=()=>{const d=dir.snapshot(),p=dup.snapshot();return d.phase==="ready"&&p.phase==="ready"&&p.directoryJobId===d.jobId&&d.jobId&&p.jobId?{directoryJobId:d.jobId,duplicateJobId:p.jobId}:null;};
        let previous=duplicateRequest();
        const sync=()=>{const next=duplicateRequest();if(JSON.stringify(next)===JSON.stringify(previous))return;previous=next; if(state.includeDuplicates){revision++;publish({...state,includeDuplicates:!!next,result:null,exportText:null,message:fwText("Scan context changed. Run a new assessment.")});}else publish({...state});};
        dir.subscribe(sync);dup.subscribe(sync);
        function configure(volume,includeDuplicates){
            if(active||typeof includeDuplicates!=="boolean"||includeDuplicates&&!duplicateRequest()||volume!==null&&(!state.page?.volumes.includes(volume)||!volume.probeSupported))return false;
            revision++;publish({...state,volume,includeDuplicates,result:null,exportText:null,message:""});return true;
        }
        async function load(offset=0){
            if(active||!uint(offset))return null;
            active="volumes";revision++;publish({...state,phase:"loading",page:null,volume:null,result:null,exportText:null,message:fwText("Loading volumes…")});
            let page=null,message;
            try{page=validateVolumePage(await invoke("storage_volume_page",{offset,limit:PAGE}),offset);message=page.volumes.length?fwText("Volumes loaded."):fwText("No volumes on this page.");}catch(e){message=fwText(String(e?.message||e));}finally{active=null;publish({...state,phase:"idle",page,message});}return page;
        }
        async function assess(exporting=false){
            if(active||exporting&&!state.result)return null;
            const volume=state.volume, d=state.includeDuplicates?duplicateRequest():null;
            if(state.includeDuplicates&&!d||!volume&&!d)return null;
            const request={volume:volume?{root:volume.root,mountId:volume.mountId}:null,duplicates:d};
            const version=revision;active=exporting?"exporting":"assessing";
            publish({...state,phase:active,result:exporting?state.result:null,exportText:null,message:exporting?fwText("Generating fresh private summary…"):fwText("Assessing storage…")});
            let result=null,message=exporting?fwText("Fresh report generated; it may differ from the previous assessment."):fwText("Assessment complete. Advisory only.");
            try{
                const raw=await invoke(exporting?"storage_health_export":"storage_health_recommendations",{request});
                if(version!==revision)return null;
                if(exporting){if(typeof raw!=="string"||raw.length>65536)fail();result=validateReport(JSON.parse(raw),request);}else result=validateAdvice(raw,request);
            }catch(e){message=fwText(String(e?.message||e));}finally{
                active=null;
                if(version===revision)publish({...state,phase:"idle",result:exporting?state.result:result,exportText:exporting&&result?JSON.stringify(result,null,2):null,message});
                else publish({...state,phase:"idle"});
            }
            return result;
        }
        return Object.freeze({snapshot:()=>state,duplicateAvailable:()=>!!duplicateRequest(),load,configure,assess,subscribe(fn){listeners.add(fn);return()=>listeners.delete(fn);}});
    }
    const session=createSession((cmd,args)=>window.__TAURI__.core.invoke(cmd,args),disk.session,duplicates.session);
    globalThis.FileWorksStorageHealth=Object.freeze({createSession,validateReport,validateAdvice,validateVolumePage,session});
    if(typeof document==="undefined")return;
    function el(tag,cls,text){const n=document.createElement(tag);if(cls)n.className=cls;if(text!==undefined)n.textContent=text;return n;}
    function btn(text,fn){const n=el("button","",text);n.type="button";n.addEventListener("click",fn);return n;}
    function render(body){
        if(!window.__TAURI__?.core?.invoke){body.append(el("p","fw-storage-notice",fwText("Storage Health requires the desktop application. No operation has been started.")));return;}
        const controls=el("section","fw-disk-block"), results=el("section","fw-disk-block"), status=el("p","fw-disk-status"), volume=el("select","path-input"), check=el("input"), label=el("label","fw-duplicate-select"), actions=el("div","fw-disk-actions"), output=el("textarea","fw-passport-export");
        status.setAttribute("role","status"); volume.setAttribute("aria-label",fwText("Volume for capacity assessment"));check.type="checkbox";label.append(check,el("span","",fwText("Include current duplicate inventory")));output.readOnly=true;output.setAttribute("aria-label",fwText("Privacy-preserving storage report JSON"));output.hidden=true;
        const refresh=btn(fwText("Refresh volumes"),()=>session.load(0)),prev=btn(fwText("Previous volumes"),()=>session.load(session.snapshot().page.offset-PAGE)),next=btn(fwText("Next volumes"),()=>session.load(session.snapshot().page.offset+PAGE)), run=btn(fwText("Assess storage"),()=>session.assess()),exportBtn=btn(fwText("Generate report JSON"),()=>session.assess(true));
        const open=id=>globalThis.FileWorksStorageStudio.controller().open(id);
        actions.append(refresh,prev,next,run,exportBtn,btn(fwText("Open Disk Analyzer"),()=>open("disk")),btn(fwText("Open Duplicate Manager"),()=>open("duplicates")));
        controls.append(el("h3","",fwText("Assessment scope")),el("p","fw-disk-note",fwText("Capacity and duplicate inventory are independent scopes. Scores do not measure SSD wear, SMART status or hardware reliability.")),volume,label,actions,status);
        results.append(el("h3","",fwText("Storage assessment")));body.append(controls,results,output);
        volume.addEventListener("change",()=>{const s=session.snapshot();session.configure(volume.value===""?null:s.page.volumes[Number(volume.value)],check.checked);});check.addEventListener("change",()=>session.configure(session.snapshot().volume,check.checked));
        let lastPage, lastResult;
        function section(name,s){
            const box=el("div","fw-health-section");box.append(el("h4","",name));
            if(!s.available){box.append(el("p","fw-disk-note",s.reason==="not_requested"?fwText("Not requested."):fwText("Unavailable: {}.", (s.reason.replaceAll("_"," ")))));return box;}
            const meter=el("progress","fw-disk-capacity");meter.max=100;meter.value=s.score;meter.setAttribute("aria-label",fwText("{} score", (name)));box.append(el("strong","",`${s.score}/100 · ${s.level.replaceAll("_"," ")}`),meter);
            if(name===fwText("Capacity"))box.append(el("p","",fwText("{} available of {} ({}%).", (disk.formatBytes(s.available_bytes)), (disk.formatBytes(s.total_bytes)), (s.available_percent.toFixed(1)))),el("p","fw-disk-note",s.scope==="filesystem"?fwText("Filesystem capacity."):fwText("Capacity may be quota-limited.")));
            else box.append(el("p","",fwText("{} known logical redundancy of {} ({}%).", (disk.formatBytes(s.redundant_logical_bytes)), (disk.formatBytes(s.inventory_logical_bytes)), (s.redundant_percent.toFixed(1)))),el("p","fw-disk-note",fwText("{} exact duplicate groups; physical savings not guaranteed.", (s.duplicate_groups))));return box;
        }
        function draw(s){
            const busy=s.phase!=="idle";if(lastPage!==s.page){lastPage=s.page;const empty=el("option","",fwText("No volume selected"));empty.value="";volume.replaceChildren(empty);s.page?.volumes.forEach((v,i)=>{const o=el("option","",`${v.displayRoot} · ${v.kind}`);o.value=String(i);o.disabled=!v.probeSupported;volume.append(o);});}
            volume.value=s.volume?String(s.page.volumes.indexOf(s.volume)):"";volume.disabled=busy||!s.page;check.checked=s.includeDuplicates;check.disabled=busy||!session.duplicateAvailable();refresh.disabled=busy;prev.disabled=busy||!s.page||s.page.offset===0;next.disabled=busy||!s.page||s.page.offset+PAGE>=s.page.total;run.disabled=busy||!s.volume&&!s.includeDuplicates;exportBtn.disabled=busy||!s.result;status.textContent=s.message;
            if(lastResult!==s.result){lastResult=s.result;results.replaceChildren(el("h3","",fwText("Storage assessment")));if(s.result){const a=s.result;results.append(section(fwText("Capacity"),a.report.capacity),section(fwText("Exact duplicate inventory"),a.report.duplicates));const list=el("ul","fw-health-recommendations");for(const r of a.prioritized_recommendations)list.append(el("li","",`${r.priority}: ${labels[r.kind]}`));results.append(el("h4","",fwText("Recommendations")),list,el("p","fw-disk-note",fwText("Advisory only. No cleanup authorized. No physical savings guaranteed.")));}else results.append(el("p","fw-disk-note",fwText("Select an assessment scope to begin.")));}
            output.hidden=!s.exportText; if(output.value!==(s.exportText||""))output.value=s.exportText||"";
        }
        const unsub=session.subscribe(draw);draw(session.snapshot());if(!session.snapshot().page&&session.snapshot().phase==="idle")void session.load(0);return unsub;
    }
    globalThis.FileWorksStorageStudio.registerPanel("health",render);
})();
