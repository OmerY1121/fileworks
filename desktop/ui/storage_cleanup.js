var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";
    const duplicates=globalThis.FileWorksStorageDuplicates, disk=globalThis.FileWorksStorageDisk;
    const MAX=4096, uint=n=>Number.isSafeInteger(n)&&n>=0, bytes=n=>typeof n==="string"&&/^\d{1,39}$/.test(n)&&BigInt(n)<(1n<<128n);
    const statuses={"nothing-selected":fwText("Nothing selected"), "ready-for-review":fwText("Ready for review"), "blocked-by-guardian":fwText("Blocked by Last Copy Guardian"), "blocked-incomplete-scan":fwText("Blocked: incomplete scan")};
    const planId=id=>typeof id==="string"&&/^cleanup-[1-9]\d{0,19}$/.test(id);
    let seq=0;
    const nextId=()=>`cleanup-${Date.now()}-${++seq}-${Array.from(crypto.getRandomValues(new Uint8Array(16)),b=>b.toString(16).padStart(2,"0")).join("")}`;
    function validatePreview(r,selection,prepared=false){
        const fail=()=>{throw Error(fwText("Invalid cleanup response"));};
        if(!r||!Object.hasOwn(statuses,r.status)||r.advisory_only!==true||r.physical_space_reclaimed!==false||typeof r.source_scan_complete!=="boolean"||r.ready_for_review!==(r.status==="ready-for-review")||!bytes(r.requested_logical_bytes)||!bytes(r.verified_logical_bytes)||!Array.isArray(r.groups)||r.groups.length>MAX)fail();
        if(prepared ? (r.ready_for_review?!planId(r.plan_id):r.plan_id!==null) : Object.hasOwn(r,"plan_id"))fail();
        const expected=new Set(selection.selections.map(([g,c])=>`${g}:${c}`));
        let paths=0,copies=0,blocked=0,total=0n,verified=0n;const groups=new Set();
        const rows=r.groups.map(g=>{
            if(!g||!uint(g.group_index)||groups.has(g.group_index)||!Array.isArray(g.selected_copy_indices)||!g.selected_copy_indices.length||g.selected_copy_indices.length>MAX||!Array.isArray(g.selected_paths)||g.selected_paths.length<g.selected_copy_indices.length||g.selected_paths.length>MAX||!g.selected_paths.every(p=>typeof p==="string"&&p.length>0)||!bytes(g.selected_logical_bytes)||typeof g.retained_copy_verified!=="boolean")fail();
            groups.add(g.group_index);
            for(const c of g.selected_copy_indices)if(!uint(c)||!expected.delete(`${g.group_index}:${c}`))fail();
            paths+=g.selected_paths.length;copies+=g.selected_copy_indices.length;total+=BigInt(g.selected_logical_bytes);
            if(g.retained_copy_verified)verified+=BigInt(g.selected_logical_bytes);else blocked++;
            return Object.freeze({...g,selected_copy_indices:Object.freeze([...g.selected_copy_indices]),selected_paths:Object.freeze([...g.selected_paths])});
        });
        const status=!copies?"nothing-selected":blocked?"blocked-by-guardian":!r.source_scan_complete?"blocked-incomplete-scan":"ready-for-review";
        if(expected.size||paths>MAX||copies>MAX||r.status!==status||r.selected_groups!==groups.size||r.selected_copies!==copies||r.selected_paths!==paths||r.blocked_groups!==blocked||BigInt(r.requested_logical_bytes)!==total||BigInt(r.verified_logical_bytes)!==verified||paths!==selection.pathCount||BigInt(selection.logicalBytes)!==total)fail();
        return Object.freeze({...r,groups:Object.freeze(rows)});
    }
    function createSession(invoke,dup,dir,idFactory=nextId){
        const listeners=new Set();let state=Object.freeze({phase:"idle",selection:null,preview:null,plan:null,jobId:null,message:""}),source=null,active=null;
        const publish=next=>{state=Object.freeze(next);for(const fn of listeners)fn(state);};
        const busy=()=>active!==null;
        function capture(){
            const d=dir.snapshot(),s=dup.snapshot(),v=dup.selection();
            if(d.phase!=="ready"||d.report?.complete!==true||s.phase!=="ready"||s.report?.complete!==true||s.directoryJobId!==d.jobId||v.directoryJobId!==d.jobId||v.duplicateJobId!==s.jobId||!v.selections.length||v.selections.length>MAX||!uint(v.pathCount)||v.pathCount<v.selections.length||v.pathCount>MAX||!bytes(v.logicalBytes))return null;
            const selections=v.selections.map(p=>Object.freeze([...p])).sort((a,b)=>a[0]-b[0]||a[1]-b[1]);
            return {report:s.report,directory:d.report,key:JSON.stringify([v.directoryJobId,v.duplicateJobId,selections,v.pathCount,v.logicalBytes]),selection:Object.freeze({...v,selections:Object.freeze(selections)})};
        }
        const same=(a,b)=>a===b||!!a&&!!b&&a.report===b.report&&a.directory===b.directory&&a.key===b.key;
        async function discardId(id){if(!planId(id))return;await invoke("storage_discard_cleanup_plan",{planId:id});}
        function retire(id){if(planId(id))void discardId(id).catch(()=>{/* Plan is no longer exposed locally. Backend report invalidation is independent. */});}
        function sync(){
            const next=capture();if(same(source,next))return;
            source=next;if(active?.kind==="simulation")active.invalidated=true;retire(state.plan?.plan_id);
            publish({...state,selection:next?.selection??null,preview:null,plan:null,message:fwText("Selection or scan changed. Run a new preview.")});
        }
        dup.subscribe(sync);dir.subscribe(sync);sync();
        async function simulate(prepared,reviewed=false){
            sync();if(busy()||!source||state.plan|| (prepared&&(!reviewed||!state.preview?.ready_for_review)))return null;
            const start=source,job={id:idFactory(),cancelled:false,kind:"simulation"};active=job;
            publish({...state,phase:prepared?"preparing":"previewing",jobId:job.id,preview:null,plan:null,message:prepared?fwText("Rechecking files and preparing plan…"):fwText("Verifying selected and retained copies…")});
            let result=null,message="";
            try{
                const {directoryJobId,duplicateJobId,selections}=start.selection;
                const raw=await invoke(prepared?"storage_prepare_cleanup_plan":"storage_cleanup_preview",{jobId:job.id,directoryJobId,duplicateJobId,selections});
                if(job.cancelled||job.invalidated||!same(start,capture())){if(prepared)retire(raw?.plan_id);throw Error(fwText("Simulation cancelled or selection changed"));}
                try{result=validatePreview(raw,start.selection,prepared);}catch(e){if(prepared)retire(raw?.plan_id);throw e;}
                message=statuses[result.status];
            }catch(e){message=fwText(String(e?.message||e));}
            finally{active=null;sync();publish({...state,phase:"idle",jobId:null,preview:result,plan:prepared&&result?.ready_for_review?result:null,message});}
            return result;
        }
        async function cancel(){
            if(active?.kind!=="simulation"||state.phase==="cancelling")return false;
            const job=active,phase=state.phase;publish({...state,phase:"cancelling",message:fwText("Requesting cancellation…")});
            try{const accepted=await invoke("storage_cancel_cleanup_simulation",{jobId:job.id});if(active===job){if(accepted===true)job.cancelled=true;publish({...state,phase:accepted===true?"cancelling":phase,message:accepted===true?fwText("Cancellation requested; waiting for verification to stop."):fwText("Cancellation not accepted; waiting for result.")});}return accepted===true;}
            catch(e){if(active===job)publish({...state,phase,message:fwText(String(e?.message||e))});return false;}
        }
        async function discard(){
            sync();if(busy()||!state.plan)return false;
            const id=state.plan.plan_id;active={kind:"discard"};publish({...state,phase:"discarding",plan:null,preview:null,message:fwText("Discarding plan…")});
            let ok=false,message;try{await discardId(id);ok=true;message=fwText("Plan discarded.");}catch(e){message=fwText("Plan unavailable locally: {}", (fwText(String(e?.message||e))));}
            finally{active=null;sync();publish({...state,phase:"idle",message});}return ok;
        }
        function claimForExecution(expected){
            sync();if(busy()||!expected||state.plan!==expected)return null;
            // Consume locally without discarding the server plan, which execution must claim.
            publish({...state,preview:null,plan:null,message:fwText("Plan submitted for execution. A new preview is required.")});
            return expected;
        }
        return Object.freeze({snapshot:()=>state,claimForExecution,preview:()=>simulate(false),prepare:reviewed=>simulate(true,reviewed===true),cancel,discard,sync,subscribe(fn){listeners.add(fn);return()=>listeners.delete(fn);}});
    }
    const session=createSession((cmd,args)=>window.__TAURI__.core.invoke(cmd,args),duplicates.session,disk.session);
    globalThis.FileWorksStorageCleanup=Object.freeze({createSession,validatePreview,session});
    if(typeof document==="undefined")return;
    function el(tag,cls,text){const n=document.createElement(tag);if(cls)n.className=cls;if(text!==undefined)n.textContent=text;return n;}
    function btn(text,fn){const n=el("button","",text);n.type="button";n.addEventListener("click",fn);return n;}
    function render(body){
        if(!window.__TAURI__?.core?.invoke){body.append(el("p","fw-storage-notice",fwText("Cleanup Simulator requires the desktop application. No operation has been started.")));return;}
        const section=el("section","fw-disk-block"),result=el("section","fw-disk-block"),summary=el("p","fw-disk-note"),status=el("p","fw-disk-status"),actions=el("div","fw-disk-actions"),details=el("div","fw-family-content");status.setAttribute("role","status");
        const open=btn(fwText("Open Duplicate Manager"),()=>globalThis.FileWorksStorageStudio.controller().open("duplicates")),preview=btn(fwText("Run cleanup preview"),()=>session.preview()),cancel=btn(fwText("Cancel simulation"),()=>session.cancel()),prepare=btn(fwText("Prepare reviewed plan"),()=>session.prepare(review.checked)),discard=btn(fwText("Discard plan"),()=>session.discard());
        const label=el("label","fw-duplicate-select"),review=el("input");review.type="checkbox";label.append(review,el("span","",fwText("I reviewed the selected paths and logical size.")));let last=null,page=0;
        const prev=btn(fwText("Previous groups"),()=>{page--;draw();}),next=btn(fwText("Next groups"),()=>{page++;draw();});
        review.addEventListener("change",()=>draw());actions.append(open,preview,cancel);section.append(el("h3","",fwText("Duplicate cleanup selection")),el("p","fw-disk-note",fwText("Only exact duplicates are eligible. Verification is read-only; nothing is moved or deleted.")),summary,actions,status);result.append(el("h3","",fwText("Review results")),details,prev,next,label,prepare,discard);const recovery=btn(fwText("Open Recovery Center"),()=>globalThis.FileWorksStorageStudio.controller().open("recovery"));result.append(recovery);body.append(section,result);
        function draw(){const s=session.snapshot(),p=s.preview,v=s.selection,busy=s.phase!=="idle";if(last!==p){last=p;page=0;review.checked=false;}
            summary.textContent=v?fwText("{} copies · {} selected paths · {} logical size", (v.selections.length), (v.pathCount), (disk.formatBytes(v.logicalBytes))):fwText("Select copies from complete scans in Duplicate Manager first.");status.textContent=s.message;preview.disabled=busy||!v||!!s.plan;cancel.disabled=!["previewing","preparing"].includes(s.phase);review.disabled=busy||!p?.ready_for_review||!!s.plan;prepare.disabled=review.disabled||!review.checked;discard.disabled=busy||!s.plan;recovery.disabled=busy||!s.plan;details.replaceChildren();prev.disabled=page===0;next.disabled=!p||((page+1)*25>=p.groups.length);
            if(!p){details.append(el("p","fw-disk-note",fwText("No current preview.")));return;}
            details.append(el("strong","",statuses[p.status]),el("p","fw-disk-note",fwText("{} groups · {} copies · {} paths · {} blocked groups", (p.selected_groups), (p.selected_copies), (p.selected_paths), (p.blocked_groups))),el("p","fw-disk-note",fwText("Requested: {} · Verified logical size: {}", (disk.formatBytes(p.requested_logical_bytes)), (disk.formatBytes(p.verified_logical_bytes)))),el("p","fw-disk-note",fwText("Logical size is not physical space reclaimed. Verification is point-in-time; the plan does not authorize deletion.")));
            if(s.plan)details.append(el("strong","fw-disk-path",fwText("Prepared plan: {}", (s.plan.plan_id))),el("p","fw-disk-note",fwText("No files moved. Execution requires a separate confirmation in Recovery Center.")));
            for(const g of p.groups.slice(page*25,(page+1)*25)){const card=el("details","fw-family-member");card.append(el("summary","",fwText("Group {} · {} · {} · {} paths", (g.group_index+1), (g.retained_copy_verified?fwText("Retained copy verified"):fwText("Blocked")), (disk.formatBytes(g.selected_logical_bytes)), (g.selected_paths.length))));for(const path of g.selected_paths)card.append(el("p","fw-disk-path",path));details.append(card);}
        }
        const unsub=session.subscribe(draw);session.sync();draw();return unsub;
    }
    globalThis.FileWorksStorageStudio.registerPanel("cleanup",render);
})();
