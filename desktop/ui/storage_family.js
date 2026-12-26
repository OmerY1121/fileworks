var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";
    const passport = globalThis.FileWorksStoragePassport;
    const disk = globalThis.FileWorksStorageDisk;
    const PAGE = 50;
    const id = v => typeof v === "string" && /^[A-Za-z0-9_-]{1,128}$/.test(v);
    const count = v => Number.isSafeInteger(v) && v >= 0;
    const hash = v => typeof v === "string" && /^[a-f0-9]{64}$/.test(v);
    const bytes = v => typeof v === "string" && /^\d{1,20}$/.test(v) && BigInt(v) <= 18446744073709551615n;
    const statuses = {NothingSelected:fwText("Nothing selected"),RetainedCopyVerified:fwText("Independent retained copy verified"),BlockedNoVerifiedCopy:fwText("Blocked: no verified retained copy"),BlockedUnverifiedSelection:fwText("Blocked: unverified selection")};
    const findings = {VerifiedSelected:fwText("Verified selected copy"),VerifiedRetained:fwText("Verified retained copy"),AliasOfSelectedIdentity:fwText("Alias of selected identity"),IdentityChanged:fwText("Identity changed"),ContentChanged:fwText("Content changed"),UnavailableOrUnreadable:fwText("Unavailable or unreadable")};
    const sameContent = (a,b) => a.latest.observation.blake3 === b.latest.observation.blake3 && a.latest.observation.logicalBytes === b.latest.observation.logicalBytes;
    function validateFamily(r,focus,offset) {
        if(r?.focusId!==focus.id || r.offset!==offset || r.historicalObservation!==true || r.ancestryGuaranteed!==false ||
            ![r.memberCount,r.associationCount,r.contentGroupCount].every(n=>count(n)&&n<=4096) || r.memberCount<1 || !count(r.historyCount) || r.historyCount<1) throw Error(fwText("Invalid family report"));
        for(const [key,total] of [["members",r.memberCount],["associations",r.associationCount],["contentGroups",r.contentGroupCount]]) {
            if(!Array.isArray(r[key]) || r[key].length!==Math.min(PAGE,Math.max(0,total-offset))) throw Error(fwText("Invalid family page"));
        }
        passport.validatePage(r.members,offset,"records");
        const member=r.members.find(m=>m.id===focus.id);
        if(member && (member.latest.sequence!==focus.latest.sequence || !sameContent(member,focus))) throw Error(fwText("Focus Passport changed; reload family"));
        const edges=new Set();
        for(const e of r.associations){
            if(!id(e?.sourceId)||!id(e.copyId)||e.sourceId===e.copyId||typeof e.recordedContentMatches!=="boolean"||edges.has(e.copyId)) throw Error(fwText("Invalid family association"));
            edges.add(e.copyId);
        }
        for(const g of r.contentGroups) if(!hash(g?.blake3)||!bytes(g.logicalBytes)||!count(g.passportCount)||g.passportCount<2||g.passportCount>r.memberCount) throw Error(fwText("Invalid content group"));
        if(!Array.isArray(r.contentVersionSequences)||!r.contentVersionSequences.length||r.contentVersionSequences[0]!==1||r.contentVersionSequences.some((n,i,a)=>!count(n)||n>r.historyCount||(i>0&&n<=a[i-1]))) throw Error(fwText("Invalid content versions"));
        return r;
    }
    function validateGuardian(r,focusId) {
        if(r?.focusId!==focusId||!Object.hasOwn(statuses,r.status)||r.advisoryOnly!==true||r.deletionAuthorized!==false||r.verifiedRetainedCopy!==(r.status==="RetainedCopyVerified")||
            ![r.selectedPaths,r.verifiedSelectedIdentities,r.verifiedRemainingIdentities,r.unverifiedSelectedPaths].every(n=>count(n)&&n<=256)||!Array.isArray(r.findings)||r.findings.length>256) throw Error(fwText("Invalid Guardian report"));
        for(const f of r.findings) if(typeof f?.displayPath!=="string"||typeof f.selected!=="boolean"||!Object.hasOwn(findings,f.state)||!(f.detail===null||typeof f.detail==="string")) throw Error(fwText("Invalid Guardian finding"));
        if(r.verifiedRetainedCopy && (r.verifiedRemainingIdentities===0||r.verifiedSelectedIdentities===0||r.unverifiedSelectedPaths!==0)) throw Error(fwText("Inconsistent Guardian result"));
        return r;
    }
    function createSession(invoke, records) {
        let state={busy:false,focus:null,page:null,selected:[],assessment:null,message:""}, generation=0, revision=records.snapshot().revision;
        const listeners=new Set();
        function publish(p){state=Object.freeze({...state,...p});for(const fn of listeners)fn(state);}
        function invalidate(){generation++;publish({focus:null,page:null,selected:[],assessment:null,message:fwText("Passport records changed. Reload the family.")});}
        function sync(){if(records.snapshot().revision!==revision){revision=records.snapshot().revision;invalidate();}}
        async function run(work){
            sync();if(state.busy||records.snapshot().busy)return null;
            const token=generation;publish({busy:true,assessment:null,message:fwText("Working…")});
            try{const result=await work();sync();if(token!==generation)return null;publish({...result.state,message:result.message||fwText("Ready.")});return result.value;}
            catch(e){if(token===generation)publish({message:fwText(String(e?.message||e))});return null;}
            finally{publish({busy:false});}
        }
        function list(offset){if(!count(offset)||offset>0xffffffff)return null;return run(async()=>({value:passport.validatePage(await invoke("storage_passport_page",{offset,limit:PAGE}),offset,"records")}));}
        function load(focusId,offset=0){
            if(!id(focusId)||!count(offset)||offset>0xffffffff)return null;
            return run(async()=>{
                publish({focus:null,page:null,selected:[]});
                const focus=passport.validateRecord(await invoke("storage_passport_get",{passportId:focusId}),focusId);
                const page=validateFamily(await invoke("storage_file_family",{passportId:focusId,offset,limit:PAGE}),focus,offset);
                return {state:{focus,page,selected:[]},value:page};
            });
        }
        function toggle(memberId,checked){
            sync();if(state.busy||typeof checked!=="boolean"||!state.focus||!state.page)return false;
            const m=state.page.members.find(r=>r.id===memberId);
            if(!m||!sameContent(m,state.focus))return false;
            const set=new Set(state.selected);if(checked)set.add(memberId);else set.delete(memberId);
            publish({selected:[...set],assessment:null,message:fwText("Selection changed. Run a fresh assessment.")});return true;
        }
        function assess(){
            sync();if(!state.focus||!state.page||!state.selected.length||state.selected.length>256)return null;
            const focusId=state.focus.id,selectedIds=[...state.selected];
            return run(async()=>{const assessment=validateGuardian(await invoke("storage_guardian_assess",{passportId:focusId,selectedIds}),focusId);return {state:{assessment},value:assessment,message:fwText("Assessment finished. Advisory only; no deletion authorized.")};});
        }
        return Object.freeze({list,load,toggle,assess,sync,snapshot:()=>state,subscribe(fn){listeners.add(fn);return()=>listeners.delete(fn);}});
    }
    const session=createSession((cmd,args)=>window.__TAURI__.core.invoke(cmd,args),passport.session);
    globalThis.FileWorksStorageFamily=Object.freeze({createSession,validateFamily,validateGuardian,sameContent,session});
    if(typeof document==="undefined")return;
    function el(tag,cls,text){const n=document.createElement(tag);if(cls)n.className=cls;if(text!==undefined)n.textContent=text;return n;}
    function btn(text,fn){const n=el("button","",text);n.type="button";n.addEventListener("click",fn);return n;}
    function block(title){const n=el("section","fw-disk-block");n.append(el("h3","",title));return n;}
    function bar(...children){const n=el("div","fw-disk-actions");n.append(...children);return n;}
    function render(body){
        if(!window.__TAURI__?.core?.invoke){body.append(el("p","fw-storage-notice",fwText("Family & Guardian requires the desktop application. No operation has been started.")));return;}
        session.sync();let disposed=false,offset=0,rows=[];
        const picker=block(fwText("Choose a focus Passport")),family=block(fwText("File family")),guardian=block(fwText("Last Copy Guardian"));
        const status=el("p","fw-disk-status");status.setAttribute("role","status");
        const list=el("div","fw-disk-list"),details=el("div","fw-family-content"),result=el("div","fw-family-content");
        const prev=btn(fwText("Previous Passports"),()=>loadList(offset-PAGE)),next=btn(fwText("Next Passports"),()=>loadList(offset+PAGE)),reload=btn(fwText("Refresh Passports"),()=>loadList(offset));
        async function loadList(at){const r=await session.list(at);if(disposed)return;if(r!==null){rows=r;offset=at;}draw();}
        const assess=btn(fwText("Verify retained copies"),()=>session.assess());
        picker.append(bar(prev,next,reload),list);family.append(details);guardian.append(el("p","fw-disk-note",fwText("Select hypothetical removals from matching recorded content. Fresh verification is read-only and is not cleanup authorization.")),assess,result);body.append(status,picker,family,guardian);
        function draw(){
            if(disposed)return;const s=session.snapshot(),p=s.page,focus=s.focus;
            const active=document.activeElement,activeKey=active?.dataset?.familyKey;
            status.textContent=s.message;prev.disabled=s.busy||offset===0;next.disabled=s.busy||rows.length<PAGE;reload.disabled=s.busy;
            list.replaceChildren();for(const r of rows){const b=btn(r.latest.observation.displayPath,()=>session.load(r.id));b.setAttribute("aria-label",fwText("Explore family {}", (r.id)));b.dataset.familyKey=`focus-${r.id}`;b.disabled=s.busy;list.append(b);}if(!rows.length)list.append(el("p","fw-disk-note",fwText("No Passport records on this page.")));
            details.replaceChildren();result.replaceChildren();assess.disabled=s.busy||!s.selected.length;
            if(!p||!focus){details.append(el("p","fw-disk-note",fwText("Choose a Passport to explore recorded relationships.")));return;}
            details.append(el("strong","fw-disk-path",fwText("Focus: {}", (focus.latest.observation.displayPath))),el("p","fw-disk-note",fwText("{} members · {} recorded associations · {} matching content groups · {} observations", (p.memberCount), (p.associationCount), (p.contentGroupCount), (p.historyCount))),el("p","fw-disk-note",fwText("Historical relationships do not prove ancestry or current file availability.")));
            const versions=el("details");versions.append(el("summary","",fwText("{} recorded content versions", (p.contentVersionSequences.length))),el("p","fw-disk-path",fwText("Observation sequences: {}", (p.contentVersionSequences.join(", ")))));details.append(versions);
            const back=btn(fwText("Previous family page"),()=>session.load(focus.id,p.offset-PAGE)),forward=btn(fwText("Next family page"),()=>session.load(focus.id,p.offset+PAGE));back.disabled=s.busy||p.offset===0;forward.disabled=s.busy||p.offset+PAGE>=Math.max(p.memberCount,p.associationCount,p.contentGroupCount);details.append(bar(back,forward),el("p","fw-disk-note",fwText("Selections reset when loading another family page.")),el("h4","",fwText("Family members")));
            for(const m of p.members){const card=el("div","fw-family-member"),matching=sameContent(m,focus),label=el("label","fw-duplicate-select"),check=el("input");check.type="checkbox";check.checked=s.selected.includes(m.id);check.disabled=s.busy||!matching;check.dataset.familyKey=`select-${m.id}`;check.setAttribute("aria-label",fwText("Select hypothetical removal {}", (m.id)));check.addEventListener("change",()=>session.toggle(m.id,check.checked));label.append(check,el("span","",matching?fwText("Hypothetical removal"):fwText("Different recorded content")));card.append(el("strong","fw-disk-path",m.latest.observation.displayPath),el("p","fw-disk-note",fwText("Passport: {}{} · {}", (m.id), (m.id===focus.id?fwText(" · Focus"):""), (disk.formatBytes(m.latest.observation.logicalBytes)))),label);details.append(card);}
            details.append(el("h4","",fwText("Recorded source → copy relationships")));for(const e of p.associations)details.append(el("p","fw-disk-path",`${e.sourceId} → ${e.copyId} · ${e.recordedContentMatches?fwText("Recorded content matches"):fwText("Recorded content differs")}`));if(!p.associations.length)details.append(el("p","fw-disk-note",fwText("No recorded associations on this page.")));
            details.append(el("h4","",fwText("Matching recorded content groups")));for(const g of p.contentGroups)details.append(el("p","fw-disk-path",fwText("{} Passports · {} · BLAKE3: {}", (g.passportCount), (disk.formatBytes(g.logicalBytes)), (g.blake3))));if(!p.contentGroups.length)details.append(el("p","fw-disk-note",fwText("No matching groups on this page.")));
            result.append(el("p","fw-disk-note",fwText("{} selected Passport(s).", (s.selected.length))));
            if(s.assessment){const a=s.assessment;result.append(el("strong","",statuses[a.status]),el("p","fw-disk-note",fwText("{} verified remaining identities · {} verified selected identities · {} unverified selected paths", (a.verifiedRemainingIdentities), (a.verifiedSelectedIdentities), (a.unverifiedSelectedPaths))),el("p","fw-disk-note",fwText("Point-in-time advisory result. No deletion authorized.")));for(const f of a.findings)result.append(el("p","fw-disk-path",`${f.displayPath} · ${f.selected?fwText("Selected"):fwText("Not selected")} · ${findings[f.state]}${f.detail?` · ${f.detail}`:""}`));}
            if(activeKey){for(const n of body.querySelectorAll("[data-family-key]"))if(n.dataset.familyKey===activeKey&&!n.disabled){n.focus();break;}}
        }
        const unsub=session.subscribe(draw),unsubPassport=passport.session.subscribe(()=>session.sync());draw();loadList(0);
        return()=>{disposed=true;unsub();unsubPassport();};
    }
    globalThis.FileWorksStorageStudio.registerPanel("family",render);
})();
