"use strict";
const {test,expect}=require("../fixtures.cjs");
const {installWorkspaceMock}=require("../workspace-mock.cjs");

async function start(page){
    await installWorkspaceMock(page);
    await page.addInitScript(()=>{
        localStorage.setItem("fw.autoFolder","off");
        localStorage.setItem("fw.thumbs","on");
        localStorage.setItem("fileworks.dualPane","false");
    });
    await page.goto("/");
    await expect(page.locator("#primary-panel .file-row").first()).toBeVisible();
}

test("filter retains numeric order and invalidates names after a reload",async({page})=>{
    await start(page);
    const result=await page.evaluate(async()=>{
        const p=explorerPanels.primary;
        let names=["doc15","doc2","doc11","other"];
        window.__fwWorkspaceMock.handlers={list_directory:({path})=>({
            path,skipped:0,entries:names.map(name=>({name,path:path+"\\"+name,kind:"file",bytes:2,modified:null}))
        })};
        const filter=text=>{
            p.searchInput.value=text;
            p.searchInput.dispatchEvent(new Event("input"));
            return p.entries.map(e=>e.name);
        };
        await p.navigate(p.current,false);
        const order=p.element.querySelector(".file-heading button");
        order.click();
        const first=filter("doc");
        const subset=filter("doc1");
        order.click();
        const reversed=filter("DO");
        names=["new"];
        await p.navigate(p.current,false);
        return [first,subset,reversed,filter("doc"),filter("new")];
    });
    expect(result).toEqual([["doc2","doc11","doc15"],["doc11","doc15"],
        ["doc15","doc11","doc2"],[],["new"]]);
});

test("Dock animation converges at simulated 60 and 120 Hz and releases the frame loop",async({page})=>{
    await start(page);
    const results=await page.evaluate(()=>{
        const button=document.querySelector(".toolbar.actions button[data-file-operation=move]");
        const icon=button.querySelector("[data-icon]");
        const dock=button.closest(".toolbar.actions");
        const box=button.getBoundingClientRect();
        const request=window.requestAnimationFrame,cancel=window.cancelAnimationFrame;
        const frames=new Map();
        let id=0;
        window.requestAnimationFrame=fn=>{frames.set(++id,fn);return id;};
        window.cancelAnimationFrame=n=>frames.delete(n);
        try{
            return [60,120].map(hz=>{
                let time=100;
                const tick=()=>{
                    const callbacks=Array.from(frames.values());
                    frames.clear();
                    for(const cb of callbacks)cb(time);
                    time+=1000/hz;
                };
                const event=()=>new PointerEvent("pointermove",{pointerType:"mouse",clientX:box.x+box.width/2});
                for(let i=0;i<50;i++)dock.dispatchEvent(event());
                const queued=frames.size;
                tick();
                for(let i=0;i<hz/20;i++)tick();
                const mid=new DOMMatrix(icon.style.transform).a;
                for(let i=0;i<hz;i++)tick();
                const peak=new DOMMatrix(icon.style.transform).a;
                dock.dispatchEvent(new PointerEvent("pointerleave"));
                for(let i=0;i<hz;i++)tick();
                return {queued,mid,peak,pending:frames.size,reset:icon.style.transform};
            });
        }finally{window.requestAnimationFrame=request;window.cancelAnimationFrame=cancel;}
    });
    for(const state of results){
        expect(state.queued).toBe(1);
        expect(state.peak).toBeGreaterThan(1.4);
        expect(state.pending).toBe(0);
        expect(state.reset).toBe("");
    }
    expect(results[0].mid).toBeCloseTo(results[1].mid,3);
    expect(results[0].peak).toBeCloseTo(results[1].peak,3);
});

test("repeated redraws reuse a thumbnail but a new snapshot fetches it again",async({page})=>{
    await start(page);
    await page.evaluate(async()=>{
        const p=explorerPanels.primary;
        window.__fwWorkspaceMock.handlers={
            list_directory:({path})=>({path,skipped:0,entries:[
                {name:"demo.png",path:path+"\\demo.png",kind:"file",bytes:64,modified:5}
            ]}),
            preview_bytes:()=>Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="),x=>x.charCodeAt(0))
        };
        await p.navigate(p.current,false);
    });
    const img=page.locator("#primary-panel .file-row img");
    const reads=()=>page.evaluate(()=>window.__fwWorkspaceMock.calls.filter(c=>c.command==="preview_bytes").length);
    await expect(img).toHaveCount(1);
    await page.evaluate(()=>explorerPanels.primary.render());
    await expect(img).toHaveCount(1);
    expect(await reads()).toBe(1);
    await page.evaluate(()=>explorerPanels.primary.navigate(explorerPanels.primary.current,false));
    await expect(img).toHaveCount(1);
    expect(await reads()).toBe(2);
});

test("short queued copies share a final panel refresh and release hidden charts",async({page})=>{
    await start(page);
    const result=await page.evaluate(async()=>{
        const mock=window.__fwWorkspaceMock;
        mock.calls.length=0;
        mock.handlers={execute_file_operation:()=>({completed:true,message:"Done"}),fw_last_copy:()=>[256,1]};
        const original=HTMLCanvasElement.prototype.getContext;
        let paints=0;
        HTMLCanvasElement.prototype.getContext=function(...args){paints++;return original.apply(this,args);};
        try{
            for(let i=0;i<12;i++)operationQueue.push({action:"copy",source:"C:\\test"+i,
                destination:"D:\\test"+i,state:"queued",policy:"reject",id:"test"+i});
            revealQueue();
            await runQueue();
            return {completed:operationQueue.filter(job=>job.state==="completed").length,
                reads:mock.calls.filter(c=>c.command==="list_directory").length,paints,
                charts:document.querySelectorAll(".transfer-rate").length};
        }finally{HTMLCanvasElement.prototype.getContext=original;}
    });
    expect(result.completed).toBe(12);
    expect(result.reads).toBeGreaterThan(0);
    expect(result.reads).toBeLessThan(12);
    expect(result.charts).toBe(0);
    expect(result.paints).toBe(0);
});

test("Turkish filter distinguishes dotted and dotless I on the cached path",async({page})=>{
    await page.addInitScript(()=>localStorage.setItem("fileworks.legal.locale","tr"));
    await start(page);
    const result=await page.evaluate(async()=>{
        const p=explorerPanels.primary;
        window.__fwWorkspaceMock.handlers={list_directory:({path})=>({
            path,skipped:0,entries:["ISIK","İSİM","I\u0307Z","dosya"].map(name=>({
                name,path:path+"/"+name,kind:"file",bytes:1,modified:5
            }))
        })};
        await p.navigate(p.current,false);
        return ["ı","i","DOSYA"].map(term=>{
            p.searchInput.value=term;
            p.searchInput.dispatchEvent(new Event("input"));
            return p.entries.map(e=>e.name);
        });
    });
    expect(result).toEqual([["ISIK"],["İSİM","I\u0307Z"],["dosya"]]);
});
