(() => {
    "use strict";
    const root = document.getElementById("compare-studio-view");
    if (!root) return;
    const kinds = [["file","File"],["binary","Binary"],["folder","Folder"],["rename","Rename / move"],["text","Text"],["json","JSON"],["csv","CSV"],["image","Image"],["merge-text","Three-way merge"],["multi","Multi-source merge"],["sync","Folder synchronization"],["recovery","Checkpoint recovery"]];
    const PAGE = 50, DISPLAY_LIMIT = 12000;
    const invoke = (name, args) => {
        const core = globalThis.__TAURI__?.core;
        if (!core?.invoke) throw new Error("Available in the FileWorks desktop application.");
        return core.invoke(name, args);
    };
    const el = (tag, text, cls) => { const n = document.createElement(tag); if (text !== undefined) n.textContent = String(text); if (cls) n.className = cls; return n; };
    const brief = v => {
        const s = typeof v === "string" ? v : JSON.stringify(v) ?? "—";
        return s.length > DISPLAY_LIMIT ? s.slice(0, DISPLAY_LIMIT) + "\n[Display truncated]" : s;
    };
    const parse = v => { if (typeof v !== "string") throw new Error("Invalid backend response"); return JSON.parse(v); };
    const option = (value, label) => { const n = el("option",label); n.value = value; return n; };
    const button = (label, action) => { const n = el("button",label); n.type = "button"; n.addEventListener("click",action); return n; };
    let busy = false, activeJob = null, lastJob = 0, session = null, plan = null, receipt = null, uncertain = false;
    let inspectedCheckpoint = null, inspectedVolume = null;
    let fields = {}, resolution = new Map(), multiChoices = new Map(), previewRequest = null;
    const shell = el("div",undefined,"fw-compare-studio");
    const form = el("section",undefined,"fw-cs-card");
    const results = el("section",undefined,"fw-cs-card");
    const status = el("p","Choose a comparison or merge tool.","fw-cs-status"); status.setAttribute("role","status");
    const title = el("h2","Compare & Merge Studio");
    const mode = el("select"); mode.id = "fw-cs-mode"; mode.setAttribute("aria-label","Studio tool");
    kinds.forEach(([v,t]) => mode.append(option(v,t)));
    const inputs = el("div",undefined,"fw-cs-grid");
    const actions = el("div",undefined,"fw-cs-row");
    const sessionActions = el("div",undefined,"fw-cs-row");
    const confirmation = el("input"); confirmation.type="checkbox"; confirmation.id="fw-cs-confirm";
    const confirmationLabel = el("label","I reviewed the complete operation plan and approve creating new files only."); confirmationLabel.htmlFor=confirmation.id;
    const confirmRow = el("div",undefined,"fw-cs-row"); confirmRow.append(confirmation,confirmationLabel);
    form.append(title,el("p","Local comparisons are read-only. Review the plan before approving changes. Replacements and removals require original retention.","fw-cs-muted"),mode,inputs,actions,status);
    shell.append(form,results,confirmRow,sessionActions); root.append(shell);
    function field(key,label,type="text",choices=[]) {
        const wrap=el("label",undefined,"fw-cs-field"); wrap.append(el("span",label));
        const input=el(type==="select"?"select":type==="textarea"?"textarea":"input");
        if(input.tagName==="INPUT") input.type=type; input.id="fw-cs-"+key; input.setAttribute("aria-label",label);
        if(type==="select") choices.forEach(([v,t])=>input.append(option(v,t)));
        if(type==="textarea") input.rows=4;
        wrap.append(input); inputs.append(wrap); fields[key]=input; return input;
    }
    function path(key,label,directory=false,save=false) {
        const input=field(key,label); input.spellcheck=false; input.autocomplete="off";
        const wrap=input.parentNode; const row=el("div",undefined,"fw-cs-path"); input.replaceWith(row); row.append(input);
        const pick=button("Browse",async()=>{
            if(busy||session!==null) return;
            const dialog=globalThis.__TAURI__?.dialog;
            try { busy=true; refresh(); const result=await (save?dialog.save({title:label}):dialog.open({title:label,directory,multiple:false})); if(typeof result==="string") input.value=result; }
            catch(e){status.textContent=String(e);} finally{busy=false;refresh();}
        });
        pick.setAttribute("aria-label","Browse "+label); pick.dataset.requiresPicker=save?"save":"open"; pick.className="path-picker"; row.prepend(pick); return input;
    }
    function val(key) { return fields[key]?.value ?? ""; }
    function required(key) { const v=val(key); if(!v.trim()) throw new Error("Fill in "+fields[key].getAttribute("aria-label")); return v; }
    function checked(key) { return Boolean(fields[key]?.checked); }
    function configure() {
        inputs.replaceChildren(); results.replaceChildren(); fields={}; inspectedCheckpoint=null;inspectedVolume=null;
        const k=mode.value;
        if(k==="merge-text") { path("base","Base file"); path("local","Local file"); path("incoming","Incoming file"); path("destination","New UTF-8 output file",false,true); }
        else if(k==="multi") { field("sources","Source directories (one absolute path per line)","textarea"); path("destination","Empty destination directory",true); field("prefer","Prefer first source for content conflicts","checkbox"); }
        else if(k==="recovery") { field("checkpoint","Checkpoint ID").addEventListener("input",()=>{inspectedCheckpoint=null;inspectedVolume=null;refresh();}); field("volumeCheckpoint","Inspect multi-volume checkpoint","checkbox").addEventListener("change",()=>{inspectedCheckpoint=null;inspectedVolume=null;refresh();}); field("index","Operation index","number").min="0"; path("destination","Original destination file",false,true); }
        else {
            const dir=["folder","rename","sync"].includes(k); path("left",dir?"Left directory":"Left file",dir); path("right",dir?"Right directory":"Right file",dir);
            if(["file","folder"].includes(k)) field("metadata","Metadata only (not proof of identical content)","checkbox");
            if(k==="text") { field("whitespace","Whitespace","select",[["Exact","Exact"],["IgnoreTrailing","Ignore trailing"],["IgnoreAll","Ignore all"]]); field("detail","Inline differences","select",[["None","None"],["Word","Word"],["Character","Character"]]); field("endings","Ignore line endings","checkbox"); }
            if(k==="csv") field("keys","Key columns (one header per line)","textarea");
            if(k==="image") field("map","Show difference map","checkbox").checked=true;
            if(k==="sync") { field("bidirectional","Bidirectional synchronization","checkbox"); field("baseline","Use captured or loaded baseline","checkbox"); field("baselineId","Baseline name"); field("deletions","Propagate verified file deletions (requires bidirectional sync and baseline)","checkbox"); }
        }
        if (["merge-text", "multi", "sync"].includes(k)) field("multiVolume", "Choose backup folders on additional volumes at execution", "checkbox");
        status.textContent="Ready."; refresh();
    }
    function refresh() {
        const connected=Boolean(globalThis.__TAURI__?.core?.invoke);
        mode.disabled=busy||session!==null;
        for(const node of inputs.querySelectorAll("input,select,textarea,button")) node.disabled=busy||session!==null||Boolean(node.dataset.requiresPicker&&!globalThis.__TAURI__?.dialog?.[node.dataset.requiresPicker]);
        const k=mode.value, merge=["merge-text","multi","sync"].includes(k);
        run.textContent=merge?"Preview merge / sync":k==="recovery"?"Inspect checkpoint":"Compare";
        run.disabled=busy||session!==null||!connected;
        cancel.disabled=activeJob===null; cancel.hidden=!busy;
        for(const n of [capture,saveBaseline,loadBaseline]) { n.hidden=k!=="sync"; n.disabled=busy||session!==null||!connected; }
        restore.hidden=k!=="recovery"; restore.disabled=busy||session!==null||!connected||inspectedCheckpoint===null||inspectedCheckpoint!==val("checkpoint");
        for(const control of [retainOutput, restoreVolume]){
            control.hidden=k!=="recovery" || !checked("volumeCheckpoint");
            control.disabled=busy || !connected || inspectedVolume!==val("checkpoint");
        }
        restorePreserving.hidden=restore.hidden; restorePreserving.disabled=restore.disabled;
        prepare.hidden=session===null||plan!==null||receipt!==null||uncertain; prepare.disabled=busy;
        repreview.hidden=!(session!==null&&previewRequest?.kind==="multi"&&plan===null&&!uncertain); repreview.disabled=busy;
        confirmRow.hidden=!(plan&&plan.executable===true&&!receipt&&!uncertain);
        confirmation.disabled=busy; execute.hidden=confirmRow.hidden; execute.disabled=busy||!confirmation.checked;
        rollback.hidden=!receipt||uncertain; rollback.disabled=busy;
        close.hidden=session===null; close.disabled=busy;
        for(const n of results.querySelectorAll("[data-resolution]")) n.disabled=busy||plan!==null||receipt!==null||uncertain;
    }
    async function job(command,args={}) {
        const previous=await invoke("compare_studio_last_id",{});
        if(!Number.isSafeInteger(previous)||previous<0) throw new Error("Invalid backend job counter");
        lastJob=Math.max(lastJob,previous)+1;
        if(!Number.isSafeInteger(lastJob)) throw new Error("Job counter exhausted");
        activeJob=lastJob; refresh();
        try { return await invoke(command,{jobId:lastJob,...args}); }
        finally { activeJob=null; refresh(); }
    }
    async function perform(action) {
        if(busy) return;
        busy=true; status.textContent="Working…"; refresh();
        try { await action(); } catch(e) { status.textContent=String(e?.message??e); }
        finally { busy=false; refresh(); }
    }
    function summary(value) { const pre=el("pre",brief(value)); results.append(pre); }
    function paged(headers,rows,render,parent=results) {
        const wrap=el("div",undefined,"fw-cs-scroll"), table=el("table"), head=el("thead"), tr=el("tr"), body=el("tbody");
        headers.forEach(h=>tr.append(el("th",h))); head.append(tr); table.append(head,body); wrap.append(table);
        const bar=el("div",undefined,"fw-cs-row"), info=el("span"); let page=0;
        const prev=button("Previous page",()=>{page--;draw();}),next=button("Next page",()=>{page++;draw();});
        function draw(){ body.replaceChildren(); for(let i=page*PAGE;i<Math.min(rows.length,(page+1)*PAGE);i++) { const r=el("tr"); for(const value of render(rows[i],i)) { const cell=el("td"); if(value instanceof Node) cell.append(value); else {
            const text=typeof value==="string"?value:JSON.stringify(value)??"—";
            if(text.length>DISPLAY_LIMIT) cell.append(textPages(text));
            else cell.textContent=text;
        } r.append(cell); } body.append(r); } info.textContent=`${rows.length? page*PAGE+1:0}–${Math.min(rows.length,(page+1)*PAGE)} of ${rows.length}`; prev.disabled=page===0; next.disabled=(page+1)*PAGE>=rows.length; refresh(); }
        bar.append(prev,info,next); parent.append(wrap,bar); draw();
    }
    function textPages(text) {
        const box=el("div",undefined,"fw-cs-field"), pre=el("pre"), info=el("span");
        const bar=el("div",undefined,"fw-cs-row"), offsets=[0];
        let end=0;
        const back=button("Previous text page",()=>{if(offsets.length>1) offsets.pop(); draw();});
        const next=button("Next text page",()=>{if(end<text.length) offsets.push(end); draw();});
        function draw(){
            const offset=offsets[offsets.length-1];
            end=Math.min(text.length,offset+DISPLAY_LIMIT);
            if(end<text.length && text.charCodeAt(end-1)>=0xd800 && text.charCodeAt(end-1)<=0xdbff) end--;
            pre.textContent=text.slice(offset,end);
            info.textContent=`UTF-16 units ${text.length?offset+1:0}–${end} of ${text.length}`;
            back.disabled=offset===0; next.disabled=end===text.length;
        }
        bar.append(back,info,next);box.append(pre,bar);bar.hidden=text.length<=DISPLAY_LIMIT;draw();return box;
    }
    function folderView(r) {
        summary(r.summary); const controls=el("div",undefined,"fw-cs-row"), filter=el("select"), order=el("select"), query=el("input"), content=el("div");
        filter.setAttribute("aria-label","Folder outcome"); filter.append(option("","All outcomes")); [...new Set(r.entries.map(e=>e.outcome))].sort().forEach(v=>filter.append(option(v,v)));
        order.setAttribute("aria-label","Folder sort"); [["asc","Path ascending"],["desc","Path descending"],["size","Largest left file"]].forEach(([v,t])=>order.append(option(v,t))); query.setAttribute("aria-label","Filter relative paths"); query.placeholder="Filter paths";
        // Only retain one ordered view. Filters never mutate the backend report.
        let sorted, lastOrder;
        const apply=()=>{
            const q=query.value.toLowerCase(), sort=order.value, outcome=filter.value;
            if (!sorted || sort!==lastOrder) {
                sorted=r.entries.slice();
                sorted.sort((a,b)=>{
                    if (sort==="size") {
                        const delta=(b.left_bytes??0)-(a.left_bytes??0);
                        if (delta) return delta;
                    }
                    return sort==="desc" ? b.relative_path.localeCompare(a.relative_path)
                        : a.relative_path.localeCompare(b.relative_path);
                });
                lastOrder=sort;
            }
            const rows=!q&&!outcome ? sorted : sorted.filter(e=>
                (!outcome||e.outcome===outcome) && (!q||e.relative_path.toLowerCase().includes(q)));
            content.replaceChildren();
            paged(["Relative path","Outcome","Left bytes","Right bytes"],rows,
                e=>[e.relative_path,e.outcome,e.left_bytes,e.right_bytes],content);
        };
        controls.append(filter,order,query,button("Apply filter",apply)); results.append(controls,content); apply();
    }
    function bytePreview(bytes, start, end) {
        if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end)
            || start < 0 || end < start || end > bytes.length) throw new Error("Invalid text range");
        let limit = Math.min(end, start + DISPLAY_LIMIT);
        while (limit > start && limit < end && (bytes[limit] & 0xc0) === 0x80) limit--;
        return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true })
            .decode(bytes.subarray(start, limit)) + (limit < end ? "\n[Display truncated]" : "");
    }
    function validatePixels(r) {
        const p = r.pixels;
        for (const side of [r.left, r.right]) {
            if (![side?.width, side?.height].every(n => Number.isSafeInteger(n) && n > 0))
                throw new Error("Invalid image dimensions");
        }
        const equal = r.left.width === r.right.width && r.left.height === r.right.height;
        if (!equal && p === null) return;
        if (!equal || !p || !Number.isSafeInteger(p.total_pixels)
            || p.total_pixels !== r.left.width * r.left.height
            || !Number.isSafeInteger(p.different_pixels) || p.different_pixels < 0
            || p.different_pixels > p.total_pixels || !Number.isInteger(p.max_channel_delta)
            || p.max_channel_delta < 0 || p.max_channel_delta > 65535)
            throw new Error("Invalid pixel comparison");
        if (p.map != null) {
            const {width, height, rgba} = p.map;
            const side = Math.max(r.left.width, r.left.height);
            const scaled = n => Math.max(1, Math.floor(n * Math.min(side, 512) / side));
            if (width !== scaled(r.left.width) || height !== scaled(r.left.height)
                || !Array.isArray(rgba) || rgba.length !== width * height * 4
                || rgba.some(v => !Number.isInteger(v) || v < 0 || v > 255))
                throw new Error("Invalid difference map");
        }
    }
    function validatePlan(data, sessionId, jobId) {
        const invalid = () => { throw new Error("Invalid plan response"); };
        if (!data || data.session_id !== sessionId || data.plan_id !== jobId
            || !Number.isSafeInteger(jobId) || jobId <= 0 || typeof data.executable !== "boolean"
            || typeof data.requires_original_retention !== "boolean" || !Array.isArray(data.operations)) invalid();
        let retains = false;
        for (const op of data.operations) {
            if (!op || Object.keys(op).length !== 1) invalid();
            const [kind, v] = Object.entries(op)[0];
            if (!["CopyFile","DeleteFile","WriteNewUtf8","CreateDirectory"].includes(kind)
                || typeof v?.destination !== "string" || !v.destination.trim()) invalid();
            if (kind === "CopyFile" && (typeof v.source !== "string" || !v.source.trim()
                || !Object.hasOwn(v, "expected_destination"))) invalid();
            if (kind === "WriteNewUtf8" && typeof v.contents !== "string") invalid();
            if (kind === "DeleteFile" || (kind === "CopyFile" && v.expected_destination !== null)) retains = true;
        }
        if (retains !== data.requires_original_retention) invalid();
    }
    function textView(r) {
        const encoder=new TextEncoder(); const a=encoder.encode(r.left_text),b=encoder.encode(r.right_text);
        const line=(bytes,ranges,start,end)=>{if(start===end) return ""; const from=ranges[start].start,to=ranges[end-1].end; return bytePreview(bytes,from,to);};
        results.append(el("p",`${r.left_encoding} → ${r.right_encoding}; ${r.line_edits.length} changed blocks; ${r.inline_edits.length} inline edits.`));
        paged(["Left lines","Left content","Right lines","Right content"],r.line_edits,e=>[`${e.left.start+1}–${e.left.end}`,el("pre",line(a,r.left_lines,e.left.start,e.left.end),"fw-cs-changed"),`${e.right.start+1}–${e.right.end}`,el("pre",line(b,r.right_lines,e.right.start,e.right.end),"fw-cs-changed")]);
        if(r.inline_edits.length){ results.append(el("h3","Inline differences (UTF-8 byte offsets)")); paged(["Left range","Left change","Right range","Right change"],r.inline_edits,e=>[e.left,el("pre",bytePreview(a,e.left.start,e.left.end)),e.right,el("pre",bytePreview(b,e.right.start,e.right.end))]); }
    }
    function imageView(r) {
        validatePixels(r);
        summary({left:r.left,right:r.right,metadata_changes:r.metadata_changes}); const p=r.pixels;
        if(!p){results.append(el("p","Pixel comparison unavailable: dimensions differ."));return;}
        results.append(el("p",`${p.different_pixels} / ${p.total_pixels} pixels differ; maximum channel delta: ${p.max_channel_delta}.`));
        if(!p.map) return; const {width,height,rgba}=p.map;
        const canvas=el("canvas");canvas.width=width;canvas.height=height;canvas.setAttribute("role","img");canvas.setAttribute("aria-label","Image difference map");canvas.getContext("2d").putImageData(new ImageData(Uint8ClampedArray.from(rgba),width,height),0,0);results.append(canvas,el("p","Black: same pixels. Red: channel differences.","fw-cs-muted"));
    }
    function showComparison(envelope,k) {
        if(envelope.kind!==k||!envelope.result)throw new Error("Unexpected comparison result");
        const r=envelope.result; results.replaceChildren(el("h3","Comparison result"));
        if(k==="folder")folderView(r);
        else if(k==="text")textView(r);
        else if(k==="image")imageView(r);
        else if(k==="json")paged(["JSON pointer","Change"],r.differences,e=>[e.pointer||"(root)",e.change]);
        else if(k==="csv"){summary({added_columns:r.added_columns,removed_columns:r.removed_columns});paged(["Row","Change","Columns"],r.rows,e=>[e.row,e.change,e.columns]);}
        else if(k==="binary"){summary(r.comparison);paged(["Byte offset","Length"],r.ranges,e=>[e.offset,e.length]);}
        else if(k==="rename"){for(const key of ["matches","ambiguous","unmatched_left","unmatched_right"]){results.append(el("h3",key.replaceAll("_"," ")));paged(["Entry"],r[key],e=>[e]);}}
        else summary(r);
    }
    function makeRequest(k) {
        if(k==="merge-text")return {kind:"text",inputs:[required("base"),required("local"),required("incoming")],destination:required("destination")};
        if(k==="multi")return {kind:"multi",sources:required("sources").split(/\r?\n/).filter(v=>v.trim()),destination:required("destination"),prefer_first:checked("prefer"),choices:Object.fromEntries(multiChoices)};
        const request={kind:k,left:required("left"),right:required("right")};
        if(k==="sync"&&checked("deletions")&&(!checked("bidirectional")||!checked("baseline")))throw new Error("File deletions require bidirectional sync and a baseline.");
        if(k==="sync")Object.assign(request,{bidirectional:checked("bidirectional"),use_baseline:checked("baseline"),propagate_file_deletions:checked("deletions")});
        if(["file","folder"].includes(k))request.metadata=checked("metadata");
        if(k==="text")Object.assign(request,{whitespace:val("whitespace"),detail:val("detail"),ignore_line_endings:checked("endings")});
        if(k==="csv")request.key_columns=val("keys").split(/\r?\n/).filter(v=>v.length);
        if(k==="image")request.difference_map=checked("map");return request;
    }
    function showPreview(data,request) {
        if(!Number.isSafeInteger(data.session_id)||data.session_id!==lastJob||data.kind!==request.kind||!data.preview)throw new Error("Unexpected merge preview");
        session=data.session_id;previewRequest=request;plan=null;receipt=null;uncertain=false;resolution.clear();confirmation.checked=false;
        results.replaceChildren(el("h3","Merge / sync preview"));const p=data.preview;
        if(data.kind==="text") {
            results.append(el("p",`${p.conflict_count} conflicts. Resolve each conflict before preparing the plan.`));
            paged(["Chunk","Content / conflict resolution"],p.chunks,(chunk,i)=>{
                if(typeof chunk.Resolved==="string")return [i+1,textPages(chunk.Resolved)];
                const c=chunk.Conflict,box=el("div",undefined,"fw-cs-field");for(const key of ["base","local","incoming"]){box.append(el("strong",key),textPages(c[key]));}
                const choice=el("select");choice.setAttribute("aria-label",`Conflict ${c.id} resolution`);choice.dataset.resolution="true";[["","Choose resolution"],["Base","Base"],["Local","Local"],["Incoming","Incoming"],["Custom","Custom text"]].forEach(([v,t])=>choice.append(option(v,t)));
                const custom=el("textarea");custom.setAttribute("aria-label",`Conflict ${c.id} custom text`);custom.dataset.resolution="true";
                const existing=resolution.get(c.id);choice.value=typeof existing==="string"?existing:existing?"Custom":"";custom.value=existing?.Custom??"";custom.hidden=choice.value!=="Custom";
                const update=()=>{custom.hidden=choice.value!=="Custom";if(!choice.value)resolution.delete(c.id);else resolution.set(c.id,choice.value==="Custom"?{Custom:custom.value}:choice.value);};choice.addEventListener("change",update);custom.addEventListener("input",update);box.append(choice,custom);return [`Conflict ${c.id}`,box];
            });
        } else { summary(p.summary); paged(["Relative path","Proposal / action","Source choice"],p.entries,e=>{
            if(data.kind!=="multi"||e.proposal!=="Unresolved")return [e.relative_path,e.proposal??e.action,"—"];
            const select=el("select");select.dataset.resolution="true";select.setAttribute("aria-label",`Source for ${e.relative_path}`);select.append(option("","Choose source"));e.candidates.filter(c=>c.kind==="File").forEach(c=>select.append(option(String(c.source_index),p.sources[c.source_index])));select.value=multiChoices.has(e.relative_path)?String(multiChoices.get(e.relative_path)):"";select.addEventListener("change",()=>{if(select.value==="")multiChoices.delete(e.relative_path);else multiChoices.set(e.relative_path,Number(select.value));});return [e.relative_path,e.kind,select];
        }); }
    }
    async function doPreview(request){const data=parse(await job("compare_studio_merge_preview",{requestJson:JSON.stringify(request)}));showPreview(data,request);status.textContent="Preview ready. No files changed.";}
    const run=button("Compare",()=>perform(async()=>{const k=mode.value;results.replaceChildren();if(k==="recovery"){inspectedCheckpoint=null;inspectedVolume=null;const checkpointId=required("checkpoint");const multiVolume=checked("volumeCheckpoint");summary(parse(await job("compare_studio_inspect_checkpoint",multiVolume?{checkpointId,multiVolume}:{checkpointId})));if(multiVolume)inspectedVolume=checkpointId;else inspectedCheckpoint=checkpointId;status.textContent="Inspection complete. No files changed.";return;}multiChoices.clear();const request=makeRequest(k);if(["merge-text","multi","sync"].includes(k))await doPreview(request);else {showComparison(parse(await job("compare_studio_run",{requestJson:JSON.stringify(request)})),k);status.textContent="Comparison complete.";}})); run.className="primary-button";
    const cancel=button("Cancel",async()=>{if(activeJob!==null)try{const id=activeJob;const accepted=await invoke("compare_studio_cancel",{jobId:id});if(activeJob===id)status.textContent=accepted?"Cancellation requested; waiting for operation to stop.":"Job not yet active or already finished; retry if needed.";}catch(e){status.textContent=String(e);}});
    const capture=button("Capture baseline",()=>perform(async()=>{if(!globalThis.confirm("Capture a new common baseline? Both folders must have identical paths and contents. Capture only an initial verified state or a reviewed successful sync; keep older saved baselines for recovery.")){status.textContent="Baseline capture not approved.";return;}const n=await job("compare_studio_capture_baseline",{left:required("left"),right:required("right")});status.textContent=`Captured baseline: ${n} entries.`;}));
    const saveBaseline=button("Save baseline",()=>perform(async()=>{await job("compare_studio_save_baseline",{baselineId:required("baselineId")});status.textContent="Baseline saved.";}));
    const loadBaseline=button("Load baseline",()=>perform(async()=>{const n=await job("compare_studio_load_baseline",{baselineId:required("baselineId")});status.textContent=`Loaded baseline: ${n} entries.`;}));
    const restore=button("Restore original to empty target",()=>perform(async()=>{const checkpointId=required("checkpoint"),destination=required("destination"),raw=required("index"),operationIndex=Number(raw);if(!Number.isSafeInteger(operationIndex)||operationIndex<0)throw new Error("Invalid operation index");if(inspectedCheckpoint!==checkpointId)throw new Error("Inspect the checkpoint first");if(!globalThis.confirm(`Restore verified original from ${checkpointId}, operation ${operationIndex}, to ${destination}? Existing files will not be overwritten.`)){status.textContent="Recovery not approved.";return;}inspectedCheckpoint=null;inspectedVolume=null;refresh();results.replaceChildren();summary(parse(await job("compare_studio_restore_original",{checkpointId,operationIndex,destination,confirmed:true})));status.textContent="Recovery response received. Review result.";}));
    function volumeRecovery(createdOutput) {
        return perform(async () => {
            const operationIndex=Number(required("index")), checkpointId=required("checkpoint");
            if(inspectedVolume!==checkpointId || !Number.isSafeInteger(operationIndex) || operationIndex<0) throw new Error("Inspect the checkpoint and select an operation index.");
            const result=parse(await job("compare_studio_recover_volume",{checkpointId,operationIndex,destination:required("destination"),createdOutput}));
            status.textContent="Recovery result: "+brief(result);
        });
    }
    const retainOutput=button("Retain newly created output",()=>volumeRecovery(true));
    const restoreVolume=button("Restore original on selected volume",()=>volumeRecovery(false));
    const restorePreserving=button("Restore original and retain replacement",()=>perform(async()=>{
        const checkpointId=required("checkpoint"),destination=required("destination"),operationIndex=Number(required("index"));
        if(!Number.isSafeInteger(operationIndex)||operationIndex<0)throw new Error("Invalid operation index");
        if(inspectedCheckpoint!==checkpointId)throw new Error("Inspect the checkpoint first");
        if(!globalThis.confirm(`Restore the verified original for ${destination}, operation ${operationIndex}, from ${checkpointId}? If a verified replacement exists, move it into the checkpoint and preserve both versions. Stop other programs from changing these files before continuing.`)){status.textContent="Recovery not approved.";return;}
        inspectedCheckpoint=null;inspectedVolume=null;refresh();results.replaceChildren();
        summary(parse(await job("compare_studio_restore_preserving_replacement",{checkpointId,operationIndex,destination,confirmed:true})));
        status.textContent="Recovery response received. Review result and retained files.";
    }));
    const prepare=button("Prepare operation plan",()=>perform(async()=>{const data=parse(await job("compare_studio_merge_prepare",{sessionId:session,resolutionsJson:JSON.stringify([...resolution].map(([conflict_id,choice])=>({conflict_id,choice})))}));validatePlan(data,session,lastJob);plan=data;confirmation.checked=false;confirmationLabel.textContent=data.requires_original_retention===true?"I reviewed the complete operation plan and approve replacement or removal from the active folder, retaining originals in the checkpoint.":"I reviewed the complete operation plan and approve creating new files only.";results.replaceChildren(el("h3","Reviewed operation plan"),el("p",`${data.operations.length} operations. ${data.executable?(data.requires_original_retention===true?"Replacement / removal: original file objects are retained in the private checkpoint on the same filesystem. Windows file copies verify source owner, DACL and supported named data streams. Other metadata may differ. Native Windows validation is pending. Stop other programs changing these files.":"New files and directories only. Rollback requires the same filesystem as the private checkpoint."):"Execution blocked: unsupported plan."}`,"fw-cs-alert"));paged(["Operation","Source / content","Destination"],data.operations,op=>{const [kind,v]=Object.entries(op)[0];return [kind,v.source??(typeof v.contents==="string"?textPages(v.contents):"—"),v.destination];});status.textContent="Review all plan pages before approving.";}));
    const execute=button("Execute approved plan",()=>perform(async()=>{if(!confirmation.checked||!plan?.executable||uncertain)return;const retainOriginals=plan.requires_original_retention===true;if(!globalThis.confirm(checked("multiVolume")?"Apply this plan using private backup folders on the selected volumes? Stop other writers before continuing.":retainOriginals?"Apply replacement/removal plan? Originals will be moved to the private same-volume checkpoint. New copies contain primary file contents only. Stop other programs changing these files. Continue?":"Apply the reviewed plan? New files and directories will be created. The destination must share the checkpoint filesystem for rollback.")){status.textContent="Execution not approved.";return;}uncertain=true;confirmation.checked=false;refresh();const args={sessionId:session,planId:plan.plan_id,confirmed:true,retainOriginals};const command=checked("multiVolume")?"compare_studio_merge_execute_volumes":"compare_studio_merge_execute";const data=parse(await job(command,args));if(data?.cancelled){uncertain=false;status.textContent="Backup folder selection cancelled.";return;}if(typeof data?.completed!=="boolean"||typeof data.checkpoint_directory!=="string"||!data.checkpoint_directory.trim())throw new Error("Invalid execution receipt. Inspect the checkpoint before continuing.");receipt=data;uncertain=false;results.replaceChildren(el("h3","Execution receipt"));summary(data);status.textContent=data.completed?"Execution recorded complete.":"Execution incomplete. Review the receipt and checkpoint.";}));
    const rollback=button("Rollback created files",()=>perform(async()=>{if(!globalThis.confirm("Rollback this session? Verified created files are retained and originals restored where possible; each retained original must be on its approved volume.")){status.textContent="Rollback not approved.";return;}const data=parse(await job("compare_studio_merge_rollback",{sessionId:session,confirmed:true}));receipt=data;results.replaceChildren(el("h3","Rollback receipt"));summary(data);status.textContent=data.rollback_error?"Rollback incomplete. Review the receipt.":"Rollback response received.";}));
    async function closeSession(discard){await job("compare_studio_merge_close",{sessionId:session,discardReceipt:discard});session=null;plan=null;receipt=null;uncertain=false;previewRequest=null;resolution.clear();confirmation.checked=false;}
    const close=button("Close merge session",()=>perform(async()=>{const discard=Boolean(receipt||uncertain);if(discard&&!globalThis.confirm("Closing may discard in-memory rollback. Keep the checkpoint ID. Close anyway?")){status.textContent="Session retained.";return;}await closeSession(discard);results.replaceChildren();status.textContent="Session closed.";}));
    const repreview=button("Apply source choices and preview again",()=>perform(async()=>{const request={...previewRequest,choices:Object.fromEntries(multiChoices)};await closeSession(false);await doPreview(request);}));
    actions.append(run,cancel,capture,saveBaseline,loadBaseline,restore,restorePreserving,restoreVolume,retainOutput);sessionActions.append(repreview,prepare,execute,rollback,close);
    confirmation.addEventListener("change",refresh);mode.addEventListener("change",configure);configure();
})();
