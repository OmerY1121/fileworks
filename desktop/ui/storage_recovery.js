var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";
    const disk=globalThis.FileWorksStorageDisk, cleanup=globalThis.FileWorksStorageCleanup;
    const PAGE=50, MAX=4096;
    const uint=n=>Number.isSafeInteger(n)&&n>=0;
    const path=p=>typeof p==="string"&&p.length>0;
    const opId=id=>typeof id==="string"&&/^op-[a-zA-Z0-9-]{1,125}$/.test(id);
    const bytes=b=>typeof b==="string"&&/^\d{1,39}$/.test(b)&&BigInt(b)<(1n<<128n);
    const nullableText=s=>s===null||typeof s==="string";
    const statuses=new Set(["candidate","missing-fingerprint","recovery-missing","unsafe-path","recovery-unavailable","original-parent-unavailable","protected-application-data","original-occupied","original-unavailable"]);
    function validateExecution(r,plan){
        const fail=()=>{throw Error(fwText("Invalid cleanup execution response; inspect History and Recovery Center before retrying."));};
        if(!r||!["completed","cancelled","stopped"].includes(r.status)||r.permanent_deletion!==false||r.physical_space_measured!==false||r.physical_space_reclaimed!==null||r.rescan_required!==true||!path(r.recovery_directory)||!uint(r.planned_paths)||r.planned_paths!==plan.selected_paths||r.planned_paths>MAX||!uint(r.completed_paths)||r.completed_paths>r.planned_paths||r.remaining_paths!==r.planned_paths-r.completed_paths||!Array.isArray(r.items)||r.items.length>r.planned_paths||r.items.length<r.completed_paths||r.items.length>r.completed_paths+1)fail();
        if((r.status==="completed")!==(r.remaining_paths===0))fail();
        const expected=new Map();for(const g of plan.groups)for(const p of g.selected_paths)expected.set(p,(expected.get(p)||0)+1);
        const ids=new Set();const items=r.items.map((item,i)=>{
            if(!item||!path(item.source)||!expected.get(item.source)||!path(item.destination)||typeof item.completed!=="boolean"||item.completed!==(i<r.completed_paths)||!nullableText(item.error)||(item.operation_id!==null&&!opId(item.operation_id))||(item.completed&&(!opId(item.operation_id)||item.error!==null))||(!item.completed&&!item.error))fail();
            if(item.operation_id!==null){if(ids.has(item.operation_id))fail();ids.add(item.operation_id);}
            expected.set(item.source,expected.get(item.source)-1);return Object.freeze({...item});
        });
        return Object.freeze({...r,items:Object.freeze(items)});
    }
    function validatePage(r,offset){
        const fail=()=>{throw Error(fwText("Invalid recovery inventory response"));};
        if(!r||r.offset!==offset||!uint(r.total)||!Array.isArray(r.items)||r.items.length!==Math.min(PAGE,Math.max(0,r.total-offset))||r.next_offset!==(offset+r.items.length<r.total?offset+r.items.length:null))fail();
        const ids=new Set();const items=r.items.map(i=>{
            if(!i||!opId(i.operation_id)||ids.has(i.operation_id)||!path(i.original_path)||!(i.recovery_path===null||path(i.recovery_path))||!bytes(i.logical_bytes)||!uint(i.started_at)||!statuses.has(i.status)||i.integrity_verified!==false||(i.status==="candidate"&&!path(i.recovery_path)))fail();
            ids.add(i.operation_id);return Object.freeze({...i});
        });return Object.freeze({...r,items:Object.freeze(items)});
    }
    function validateRestore(r,id){
        if(!r||r.original_operation_id!==id||!opId(r.operation_id)||r.operation_id===id||r.rescan_required!==true||typeof r.operation_succeeded!=="boolean"||typeof r.journal_recorded!=="boolean"||r.completed!==(r.operation_succeeded&&r.journal_recorded)||!nullableText(r.error)||!nullableText(r.journal_error)||r.operation_succeeded!==(r.error===null)||r.journal_recorded!==(r.journal_error===null))throw Error(fwText("Invalid restore response; inspect History and Recovery Center before retrying."));
        return Object.freeze({...r});
    }
    function createSession(invoke,plans,dir){
        let state=Object.freeze({phase:"idle",page:null,execution:null,restore:null,planId:null,message:""});const listeners=new Set();let active=null;
        const publish=next=>{state=Object.freeze(next);for(const fn of listeners)fn(state);};
        const message=e=>fwText(String(e?.message||e));
        const available=()=>!active&&plans.snapshot().phase==="idle"&&["idle","ready"].includes(dir.snapshot().phase);
        async function load(offset=0){
            if(!available()||!uint(offset))return null;
            active={kind:"load"};publish({...state,phase:"loading",page:null,message:fwText("Loading recovery inventory…")});
            let result=null,text;
            try{result=validatePage(await invoke("storage_cleanup_recovery_page",{offset,limit:PAGE}),offset);text=result.items.length?fwText("Recovery inventory loaded. Integrity will be verified at restore time."):fwText("No recovery entries on this page.");}
            catch(e){text=message(e);}finally{active=null;publish({...state,phase:"idle",page:result,message:text});}return result;
        }
        async function execute(expected,confirmed){
            if(confirmed!==true||!available()||dir.snapshot().phase!=="ready"||!expected||plans.snapshot().plan!==expected)return null;
            const plan=plans.claimForExecution(expected);if(!plan)return null;
            active={kind:"execute",id:plan.plan_id};const release=dir.beginMutation();
            if(!release){active=null;return null;}
            publish({...state,phase:"executing",planId:plan.plan_id,page:null,execution:null,restore:null,message:fwText("Moving reviewed files to Recovery Vault…")});
            let result=null,text;
            try{result=validateExecution(await invoke("storage_execute_cleanup_plan",{planId:plan.plan_id,confirmed:true}),plan);text=fwText("Cleanup {}: {}/{} paths confirmed and journaled. {} not confirmed. Run a new scan.", (result.status), (result.completed_paths), (result.planned_paths), (result.remaining_paths));if(result.session_reset_error)text+=fwText(" Session reset warning: {}", (result.session_reset_error));}
            catch(e){text=fwText("Cleanup result unavailable: {}. Some files may already have moved; inspect History and Recovery Center. Do not retry the old plan.", (message(e)));try{await invoke("storage_discard_cleanup_plan",{planId:plan.plan_id});}catch{/* Already consumed or unavailable. */}}
            finally{release();active=null;publish({...state,phase:"idle",planId:null,execution:result,message:text});}return result;
        }
        async function cancel(){
            if(active?.kind!=="execute"||state.phase!=="executing")return false;
            const job=active;publish({...state,phase:"cancelling",message:fwText("Requesting cancellation…")});
            try{await invoke("storage_cancel_cleanup_execution",{planId:job.id});if(active===job)publish({...state,message:fwText("Cancellation requested. Previously moved files remain in Recovery Vault; waiting for result.")});return true;}
            catch(e){if(active===job)publish({...state,phase:"executing",message:message(e)});return false;}
        }
        async function restore(row,confirmed){
            if(confirmed!==true||!available()||!row||row.status!=="candidate"||!state.page?.items.includes(row))return null;
            active={kind:"restore"};const release=dir.beginMutation();if(!release){active=null;return null;}
            publish({...state,phase:"restoring",page:null,restore:null,message:fwText("Verifying and restoring to original location…")});
            let result=null,text;
            try{result=validateRestore(await invoke("storage_restore_cleanup_move",{operationId:row.operation_id,confirmed:true}),row.operation_id);text=result.completed?fwText("Restore completed and journaled. Run a new scan."):fwText("Restore not fully confirmed. Operation: {}; journal: {}. Inspect History before retrying. {} {}", (result.operation_succeeded?"succeeded":"failed"), (result.journal_recorded?"recorded":fwText("not recorded")), (result.error||""), (result.journal_error||""));if(result.session_reset_error)text+=fwText(" Session reset warning: {}", (result.session_reset_error));}
            catch(e){text=fwText("Restore result unavailable: {}. Inspect History and refresh recovery inventory before retrying.", (message(e)));}
            finally{release();active=null;publish({...state,phase:"idle",restore:result,message:text});}return result;
        }
        return Object.freeze({snapshot:()=>state,available,load,execute,cancel,restore,subscribe(fn){listeners.add(fn);return()=>listeners.delete(fn);}});
    }
    const session=createSession((cmd,args)=>window.__TAURI__.core.invoke(cmd,args),cleanup.session,disk.session);
    globalThis.FileWorksStorageRecovery=Object.freeze({createSession,validateExecution,validatePage,validateRestore,session});
    if(typeof document==="undefined")return;
    function el(tag,cls,text){const n=document.createElement(tag);if(cls)n.className=cls;if(text!==undefined)n.textContent=text;return n;}
    function btn(text,fn){const n=el("button","",text);n.type="button";n.addEventListener("click",fn);return n;}
    function render(body){
        if(!window.__TAURI__?.core?.invoke){body.append(el("p","fw-storage-notice",fwText("Recovery Center requires the desktop application. No operation has been started.")));return;}
        const executeBox=el("section","fw-disk-block"),inventory=el("section","fw-disk-block"),result=el("section","fw-disk-block"),status=el("p","fw-disk-status"),summary=el("p","fw-disk-note"),rows=el("div","fw-family-content"),out=el("div","fw-family-content");status.setAttribute("role","status");
        const review=el("input");review.type="checkbox";const label=el("label","fw-duplicate-select");label.append(review,el("span","",fwText("I confirm moving the reviewed paths to Recovery Vault. This is not permanent deletion.")));
        let plan=null,selected=null,lastPage=null,resultPage=0,lastResult=null;
        const execute=btn(fwText("Move reviewed files to Recovery Vault"),()=>session.execute(plan,review.checked)),cancel=btn(fwText("Cancel cleanup execution"),()=>session.cancel()),open=btn(fwText("Open Cleanup Simulator"),()=>globalThis.FileWorksStorageStudio.controller().open("cleanup")),refresh=btn(fwText("Refresh recovery inventory"),()=>session.load()),prev=btn(fwText("Previous recovery page"),()=>session.load(Math.max(0,(lastPage?.offset||0)-PAGE))),next=btn(fwText("Next recovery page"),()=>session.load(lastPage.next_offset));
        const restoreCheck=el("input");restoreCheck.type="checkbox";const restoreLabel=el("label","fw-duplicate-select");restoreLabel.append(restoreCheck,el("span","",fwText("I confirm restoring the selected file to its original location.")));const selectedInfo=el("p","fw-disk-path"),restore=btn(fwText("Restore selected file"),()=>session.restore(selected,restoreCheck.checked));
        const prevResult=btn(fwText("Previous execution items"),()=>{resultPage--;draw();}),nextResult=btn(fwText("Next execution items"),()=>{resultPage++;draw();});
        executeBox.append(el("h3","",fwText("Execute reviewed cleanup")),el("p","fw-disk-note",fwText("Same-volume recovery moves only. A stopped operation can leave some files in Recovery Vault; physical space savings are not measured.")),summary,open,label,execute,cancel,status);
        result.append(el("h3","",fwText("Operation result")),out,prevResult,nextResult);
        inventory.append(el("h3","",fwText("Recovery inventory")),el("p","fw-disk-note",fwText("Only completed cleanup journal entries are listed. Candidate status is advisory; unresolved operations must be inspected in History.")),refresh,rows,prev,next,selectedInfo,restoreLabel,restore);body.append(executeBox,result,inventory);
        function draw(){
            const s=session.snapshot(),p=cleanup.session.snapshot().plan,busy=!session.available();
            if(plan!==p){plan=p;review.checked=false;}if(lastPage!==s.page){lastPage=s.page;selected=null;restoreCheck.checked=false;}
            if(lastResult!==s.execution){lastResult=s.execution;resultPage=0;}
            status.textContent=s.message;summary.textContent=p?fwText("{} · {} paths · {} verified logical size", (p.plan_id), (p.selected_paths), (disk.formatBytes(p.verified_logical_bytes))):fwText("No current reviewed plan. Prepare one in Cleanup Simulator.");
            review.disabled=busy||!p;execute.disabled=review.disabled||!review.checked;cancel.disabled=s.phase!=="executing";refresh.disabled=busy;prev.disabled=busy||!s.page||s.page.offset===0;next.disabled=busy||!s.page||s.page.next_offset===null;
            restoreCheck.disabled=busy||!selected;restore.disabled=restoreCheck.disabled||!restoreCheck.checked;selectedInfo.textContent=selected?fwText("Restore to: {}", (selected.original_path)):fwText("Select a candidate to restore.");
            rows.replaceChildren();if(!s.page)rows.append(el("p","fw-disk-note",fwText("Refresh to view recovery inventory.")));else if(!s.page.items.length)rows.append(el("p","fw-disk-note",fwText("No recovery entries on this page.")));
            for(const row of s.page?.items||[]){const card=el("div","fw-family-member");const choose=btn(fwText("Select {}", (row.operation_id)),()=>{selected=row;restoreCheck.checked=false;draw();});choose.disabled=busy||row.status!=="candidate";choose.setAttribute("aria-pressed",String(selected===row));card.append(el("strong","",row.status),el("p","fw-disk-path",row.original_path),el("p","fw-disk-path",row.recovery_path||fwText("Recovery path unavailable")),el("p","fw-disk-note",fwText("{} · {} · Integrity not yet verified", (disk.formatBytes(row.logical_bytes)), (row.operation_id))),choose);rows.append(card);}
            out.replaceChildren();const r=s.execution;prevResult.disabled=resultPage===0;nextResult.disabled=!r||(resultPage+1)*25>=r.items.length;
            if(r){out.append(el("strong","",fwText("{}: {}/{} paths confirmed", (r.status), (r.completed_paths), (r.planned_paths))),el("p","fw-disk-path",r.recovery_directory));for(const item of r.items.slice(resultPage*25,(resultPage+1)*25)){const card=el("div","fw-family-member");card.append(el("strong","",item.completed?fwText("Moved and journaled"):fwText("Not confirmed — inspect History")),el("p","fw-disk-path",item.source),el("p","fw-disk-path",item.destination),el("p","fw-disk-note",item.operation_id||fwText("No operation ID")));if(item.error)card.append(el("p","",item.error));out.append(card);}}
            if(s.restore)out.append(el("p","",fwText("Restore operation: {} · {}", (s.restore.operation_id), (s.restore.completed?fwText("Completed"):fwText("Not fully confirmed")))));if(!r&&!s.restore)out.append(el("p","fw-disk-note",fwText("No confirmed operation result in this session.")));
        }
        review.addEventListener("change",draw);restoreCheck.addEventListener("change",draw);const unsub=[session.subscribe(draw),cleanup.session.subscribe(draw),disk.session.subscribe(draw)];draw();return()=>unsub.forEach(fn=>fn());
    }
    globalThis.FileWorksStorageStudio.registerPanel("recovery",render);
})();
