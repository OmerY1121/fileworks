"use strict";
globalThis.fwDesk=(()=>{
    const tr=globalThis.fileonautLocale==="tr";
    const t=(en,turkish)=>tr?turkish:en;
    const el=(tag,txt="")=>Object.assign(document.createElement(tag),{textContent:txt});
    function btn(txt,fn){
        const b=el("button",txt);
        b.type="button";
        b.onclick=fn;
        return b;
    }
    // Keep byte counts exact through subtraction, including quota-limited volumes.
    const byteCount=value=>{
        if(Number.isSafeInteger(value) && value>=0)return BigInt(value);
        if(typeof value==="string" && /^\d{1,39}$/.test(value))return BigInt(value);
        throw Error("Unknown size");
    };
    const localNumber=text=>tr?text.replace(".",","):text;
    const bytes=value=>localNumber(FileonautStorageDisk.formatBytes(String(value)));
    const volumeRoot=path=>/^[a-z]:[\\/]/i.test(path)?path[0].toUpperCase()+":\\":null;
    let probeQueue=Promise.resolve();
    function readSpace(root,current){
        const probe=probeQueue.then(async()=>{
            if(!root || !current())return null;
            const result=await explorerInvoke("storage_probe_volume",{root,mountId:null});
            return result?.space;
        });
        probeQueue=probe.catch(()=>null);
        return probe;
    }

    function meterDetails(space){
        const lines=[];
        if(space.usedPercent>=90)lines.push(fwText("Low disk space"));
        lines.push(fwText("{}% used",localNumber(space.usedPercent.toFixed(1))));
        for(const [label,value] of [[fwText("Total"),space.totalBytes],[fwText("Used"),space.usedBytes],
            [fwText("Free space"),space.freeBytes],[fwText("Available to caller"),space.availableBytes]]){
            if(label===fwText("Available to caller") && space.freeBytes===value)continue;
            if(typeof value==="string" && /^\d{1,39}$/.test(value))lines.push(label+" · "+bytes(value));
        }
        return lines.join("\n");
    }
    function bindMeter(meter){
        const detail=el("div");
        detail.hidden=true;
        detail.className="drive-detail";
        detail.setAttribute("role","tooltip");
        document.body.append(detail);
        function show(){
            if(meter.hidden || !meter.getClientRects().length)return;
            detail.textContent=meter.dataset.details;
            detail.hidden=false;
            const b=meter.getBoundingClientRect();
            detail.style.left=Math.max(4,b.right-detail.offsetWidth)+"px";
            detail.style.top=Math.max(4,b.top-detail.offsetHeight-8)+"px";
        }
        const hide=()=>{detail.hidden=true;};
        meter.tabIndex=0;
        meter.onmouseenter=meter.onfocus=show;
        meter.onmouseleave=meter.onblur=hide;
        meter.onkeydown=e=>{if(e.key==="Escape")hide();};
        window.addEventListener("resize",hide);
        window.addEventListener("blur",hide);
        return hide;
    }

    const pendingSpace=new WeakMap();
    function copyPreview(box,destination,items){
        const old=pendingSpace.get(box);
        clearTimeout(old?.timer);
        pendingSpace.delete(box);
        box.hidden=true;
        box.replaceChildren();
        box.classList.remove("shortfall");
        if(!destination || !items?.length)return;
        const root=volumeRoot(destination);
        const token={};
        pendingSpace.set(box,token);
        const current=()=>pendingSpace.get(box)===token && box.closest("dialog")?.open;
        function unavailable(){
            if(!current())return;
            box.hidden=false;
            box.textContent=fwText("Space estimate unavailable");
        }
        if(!root)return unavailable();
        async function estimate(){
            if(!current())return;
            box.hidden=false;
            box.textContent=fwText("Working…");
            try{
                let required=0n;
                for(const item of items){
                    if(!current())return;
                    const value=item.kind==="directory"
                        ? await explorerInvoke("workspace_action",{action:"size",path:item.path,name:""})
                        : item.bytes;
                    required+=byteCount(value);
                }
                const space=await readSpace(root,current);
                if(!current())return;
                const free=byteCount(space?.freeBytes);
                const quota=byteCount(space.availableBytes??space.freeBytes);
                const available=free<quota?free:quota;
                const remaining=available-required;
                const label=remaining<0?fwText("Additional space needed"):fwText("Estimated available space after copying");
                box.classList.toggle("shortfall",remaining<0);
                box.textContent=root.slice(0,2)+" · "+label+" · "+bytes(remaining<0?-remaining:remaining);
            }catch{unavailable();}
        }
        if(items.some(item=>item.kind==="directory")){
            box.hidden=false;
            box.append(btn(fwText("Calculate including folders"),estimate));
        }else token.timer=setTimeout(estimate,180);
    }
    const sizes=new WeakMap();
    const pending=new WeakSet();
    const label=t("Show folder size","Klasör boyutunu göster");
    const lockLabel=t("Apps using this file","Dosyayı kullanan uygulamalar");
    const autoLabel=t("Refresh open folders automatically","Açık klasörleri otomatik yenile");
    const compareLabel=t("Compare with destination","Hedeftekiyle karşılaştır");
    const num=n=>n.toLocaleString(globalThis.fileonautLocale,{maximumFractionDigits:2});
    function displaySize(row,e){
        if(row?.fwEntry!==e || !sizes.has(e))return;
        const box=row.querySelector(".file-size");
        if(box)box.textContent=formatFileSize(sizes.get(e));
    }
    function currentRows(p){
        for(const row of p.list.querySelectorAll(".file-row")){
            if(row.fwEntry)displaySize(row,row.fwEntry);
        }
    }
    async function size(p,e){
        if(pending.has(e))return;
        pending.add(e);
        showOperationMessage(t("Calculating size…","Boyut hesaplanıyor…"),true);
        try{
            const n=Number(await explorerInvoke("workspace_action",{action:"size",path:e.path,name:""}));
            if(!Number.isFinite(n)||n<0)throw Error(t("Size unavailable","Boyut alınamadı"));
            sizes.set(e,n);
            currentRows(p);
            showOperationMessage(e.name+" · "+formatFileSize(n),true);
        }finally{pending.delete(e);}
    }
    function conflictButton(d,source,target){
        const block=el("div"), result=el("p");
        result.setAttribute("role","status");
        for(const [name,e] of [[t("Source","Kaynak"),source],[t("Destination","Hedef"),target]]){
            const time=e.modified==null?"—":new Date(e.modified*1000).toLocaleString(globalThis.fileonautLocale);
            block.append(el("p",name+" · "+e.path+" · "+formatFileSize(e.bytes??null)+" · "+time));
        }
        const check=btn(t("Compare contents","İçeriği karşılaştır"),async()=>{
            check.disabled=true;
            result.textContent=t("Comparing…","Karşılaştırılıyor…");
            try{
                const same=await explorerInvoke("compare_file_contents",{first:source.path,second:target.path});
                result.textContent=same===true?t("Same contents","İçerik aynı"):
                    same===false?t("Different contents","İçerik farklı"):t("Unknown","Bilinmiyor");
            }catch{result.textContent=t("Could not compare files.","Dosyalar karşılaştırılamadı.");}
            finally{check.disabled=false;}
        });
        block.className="fw-conflict";
        block.append(check,result);
        d.append(block);
    }
    function commands(panel,add,dialog,fileUsers){
        const e=panel.selected;
        if(!e?.path)return;
        if(e.kind==="directory")add("usage",label,()=>size(panel,e));
        if(e.kind!=="file")return;
        add("settings",lockLabel,fileUsers);
        const other=Object.values(explorerPanels).find(o=>o!==panel);
        if(!dualPane||!other?.current||other.busy)return;
        const matches=(other.allEntries||[]).filter(x=>x.kind==="file"&&x.path&&
            x.name.toLowerCase()===e.name.toLowerCase()&&x.path!==e.path);
        if(matches.length===1)add("compare",compareLabel,()=>conflictButton(dialog(compareLabel),e,matches[0]));
    }
    function conflicts(before,pairs){
        if(!pairs?.length)return;
        const container=el("div");
        const watcher=new MutationObserver(()=>{
            watcher.disconnect();
            container.remove();
        });
        watcher.observe(before,{childList:true});
        before.after(container);
        const box=el("details");
        box.append(el("summary",compareLabel+" ("+pairs.length+")"));
        let count=0;
        const more=btn(t("More","Devamı"),draw);
        function draw(){
            more.remove();
            for(const [source,target] of pairs.slice(count,count+10))conflictButton(box,source,target);
            count+=10;
            if(count<pairs.length)box.append(more);
        }
        box.ontoggle=()=>{if(box.open&&!count)draw();};
        container.append(box);
    }
    let drag=null;
    function draggable(el,panel,tab){
        el.fwTab=tab;
        // WebView2 reserves native drops for files. Keep tab gestures inside the page.
        let suppress=false;
        el.onpointerdown=e=>{
            if(e.button!==0 || !e.isPrimary || panel.busy)return;
            suppress=false;
            el.setPointerCapture(e.pointerId);
            drag={panel,tab,id:e.pointerId,x:e.clientX,y:e.clientY};
        };
        el.onpointermove=e=>{
            if(drag?.tab!==tab||drag.id!==e.pointerId)return;
            if(Math.hypot(e.clientX-drag.x,e.clientY-drag.y)>=6){
                suppress=true;
                el.classList.add("tab-dragging");
            }
        };
        el.onlostpointercapture=()=>{
            if(drag?.tab===tab)drag=null;
            el.classList.remove("tab-dragging");
        };
        el.onpointerup=async e=>{
            if(drag?.tab!==tab||drag.id!==e.pointerId)return;
            const data=drag;
            drag=null;
            if(!suppress)return;
            const hit=document.elementFromPoint(e.clientX,e.clientY);
            const target=Object.values(explorerPanels).find(p=>p.element.contains(hit));
            if(target)await target.fwTabs.drop(data,hit.closest("button")?.fwTab);
        };
        el.addEventListener("click",e=>{
            if(suppress && e.detail)e.stopImmediatePropagation();
            suppress=false;
        },true);
    }
    function bind(panel,api){
        panel.fwTabs=api;
        api.drop=async({panel:from,tab},before)=>{
            const path=tab.path;
            if(panel.busy||from.busy||!panel.current||before===tab||!from.fwTabs.has(tab))return;
            if(panel===from){api.reorder(tab,before);return;}
            if(!dualPane || !await api.receive(tab,before))return;
            if(tab.path===path && !tab.pinned && !from.busy)await from.fwTabs.detach(tab);
        };
    }
    function changed(a,b){
        if(a.length!==b.length)return true;
        // Native listings are ordered. Compare in place instead of allocating
        // a second index for every unchanged directory.
        let byName;
        return b.some((e,i)=>{
            let old=a[i];
            if(old.path!==e.path || old.name!==e.name){
                if(!byName){
                    byName=new Map();
                    for(const entry of a)byName.set(entry.path||entry.name,entry);
                }
                old=byName.get(e.path||e.name);
            }
            return !old || old.path!==e.path || old.kind!==e.kind || old.name!==e.name ||
                old.bytes!==e.bytes || old.modified!==e.modified;
        });
    }
    function reselect(e,entries){
        if(!e?.path)return null;
        const n=entries.get(e.path);
        return n&&n.kind===e.kind&&n.modified===e.modified&&n.bytes===e.bytes?n:null;
    }
    let automatic=readPreference("fw.autoFolder","on")==="on";
    const reading=new WeakSet(), watching=new WeakSet(), refreshPending=new WeakSet();
    const watcher=(p,path)=>explorerInvoke("folder_changed",{
        secondary:p===explorerPanels.secondary,path
    });
    function release(p){
        if(!watching.delete(p))return;
        refreshPending.add(p);
        watcher(p,null).catch(()=>{});
    }
    function idle(p){
        return automatic && !document.hidden && !byId("explorer-view").hidden &&
            p.current && !p.busy && !p.element.hidden && !queueRunning &&
            !window.fileonautTrashRunning && !window.fileonautRecoveryRunning &&
            !drag && !document.querySelector("dialog[open],.drop-target,[aria-expanded=true][aria-haspopup]") &&
            !p.element.querySelector("input:focus,[contenteditable=true]:focus");
    }
    async function refresh(p){
        if(!explorerInvoke||!idle(p)||reading.has(p)||!p.allEntries||!p.fwRefresh)return;
        reading.add(p);
        const path=p.current,prior=p.allEntries;
        try{
            watching.add(p);
            // Never lose a notification if the directory becomes busy or
            // the read fails between acknowledging a change and applying it.
            const dirty=await watcher(p,path).catch(()=>true);
            if(dirty===false && !refreshPending.has(p))return;
            refreshPending.add(p);
            if(!idle(p)||p.current!==path||prior!==p.allEntries)return;
            const next=await explorerInvoke("list_directory",{path});
            if(!idle(p)||p.current!==path||prior!==p.allEntries||next.path!==path||
               !Array.isArray(next.entries)||next.skipped>p.skipped)return;
            refreshPending.delete(p);
            if(next.skipped===p.skipped&&!changed(prior,next.entries))return;
            const byPath=new Map();
            for(const entry of next.entries)byPath.set(entry.path,entry);
            const keep=e=>reselect(e,byPath);
            const focus=p.list.contains(document.activeElement)?document.activeElement.closest(".file-row")?.fwEntry:null;
            const top=p.list.scrollTop;
            p.skipped=next.skipped;
            p.allEntries=next.entries;
            p.marked=new Set(Array.from(p.marked,keep).filter(Boolean));
            p.anchor=keep(p.anchor);
            p.selected=p.marked.size===1?[...p.marked][0]:null;
            p.fwRefresh();
            p.list.scrollTop=top;
            if(focus){
                const i=p.entries.indexOf(keep(focus));
                if(i>=0)p.rowAt?.(i)?.focus({preventScroll:true});
            }
        }catch{ /* Keep the current listing when a device goes offline. */ }
        finally{reading.delete(p);}
    }
    const historyKey="fw.recentCopyStats";
    function history(){
        try{
            const items=JSON.parse(readPreference(historyKey,"[]"));
            return Array.isArray(items)?items.filter(r=>r&&Number.isFinite(r.at)&&
                Number.isFinite(r.bytes)&&Number.isFinite(r.seconds)&&r.seconds>0).slice(0,50):[];
        }catch{return [];}
    }
    function drawHistory(){
        const list=document.querySelector("#fw-copy-list");
        if(!list)return;
        const stats=history();
        list.parentElement.hidden=!stats.length;
        if(!list.parentElement.open || activePage!=="history")return;
        list.replaceChildren();
        for(const r of stats){
            const time=new Date(r.at).toLocaleString(globalThis.fileonautLocale);
            list.append(el("p",time+" · "+formatFileSize(r.bytes)+" · "+num(r.seconds)+
                t(" s"," sn")+" · "+num(r.bytes/1e6/r.seconds)+" MB/s"));
        }
        list.parentElement.hidden=!list.childElementCount;
    }
    async function finished(job){
        if(job.state!=="completed" || job.action!=="copy" || job.archive)return;
        try{
            const r=await explorerInvoke("fw_last_copy",{id:job.id});
            if(!r||!(r[0]>0&&r[1]>0))return;
            const rows=[{at:Date.now(),bytes:r[0],seconds:r[1]},...history()].slice(0,50);
            savePreference(historyKey,JSON.stringify(rows));
            if(activePage==="history")drawHistory();
        }catch{ /* Statistics never change a completed operation. */ }
    }
    function install(){
        if(!explorerInvoke)return;
        const limit=el("select"),caption=el("label",t("Copy limit ","Kopyalama sınırı "));
        limit.id="fw-copy-limit";
        for(const n of [0,1,5,10,20,50,100,200,500]){
            limit.add(new Option(n?n+" MB/s":t("Unlimited","Sınırsız"),String(n)));
        }
        caption.append(limit);
        byId("queue-note").before(caption);
        let previous="0";
        async function setLimit(){
            limit.disabled=true;
            try{
                await explorerInvoke("fw_copy_limit",{mbps:Number(limit.value)});
                previous=limit.value;
                savePreference("fw.copyMB",previous);
            }catch{
                limit.value=previous;
                showOperationMessage(t("Limit unavailable","Sınır uygulanamadı"),false);
            }finally{limit.disabled=false;}
        }
        limit.onchange=setLimit;
        limit.value=readPreference("fw.copyMB","0");
        if(!limit.value)limit.value="0";
        if(limit.value!=="0")setLimit();
        const section=el("details"),list=el("div");
        list.id="fw-copy-list";
        section.append(el("summary",t("Copy times and average speeds","Kopyalama süreleri ve ortalama hızlar")),
            btn(t("Clear statistics","İstatistikleri temizle"),()=>{
                savePreference(historyKey,"[]");
                drawHistory();
            }),list);
        byId("history-status").before(section);
        section.ontoggle=drawHistory;
        document.addEventListener("fileworks:history-visible",drawHistory);
        const label=el("label");
        label.className="settings-checkbox";
        const auto=el("input");
        auto.type="checkbox";
        auto.checked=automatic;
        auto.onchange=()=>{
            automatic=auto.checked;
            savePreference("fw.autoFolder",automatic?"on":"off");
            syncWatchers();
        };
        label.append(auto," "+autoLabel);
        const pref=byId("restore-tabs");
        (pref?.closest("label")||pref||byId("queue-note")).after(label);
        const panels=Object.values(explorerPanels);
        for(const p of panels){
            new MutationObserver(records=>{
                for(const r of records)for(const row of r.addedNodes)if(row.fwEntry)displaySize(row,row.fwEntry);
            }).observe(p.list,{childList:true});
        }
        let turn=0,timer=null;
        function syncWatchers(){
            const active=automatic && !document.hidden && !byId("explorer-view").hidden;
            for(const panel of panels)if(!active||panel.element.hidden)release(panel);
            if(!active){
                clearInterval(timer);
                timer=null;
            }else if(timer===null){
                timer=setInterval(()=>{
                    const list=panels.filter(p=>!p.element.hidden);
                    if(list.length)refresh(list[turn++%list.length]);
                },3000);
            }
        }
        document.addEventListener("visibilitychange",syncWatchers);
        const visibility=new MutationObserver(syncWatchers);
        for(const element of [byId("explorer-view"),...panels.map(p=>p.element)])
            visibility.observe(element,{attributes:true,attributeFilter:["hidden"]});
        syncWatchers();
    }
    document.addEventListener("DOMContentLoaded",install,{once:true});
    return {commands,draggable,bind,finished,conflicts,volumeRoot,readSpace,bindMeter,meterDetails,copyPreview};
})();
