"use strict";
const {test}=require("node:test");
const {strict:assert}=require("node:assert");
const source=require("node:fs").readFileSync(require("node:path").join(__dirname,"../../ui/workspace_tools.js"),"utf8");
function setup(invoke=async()=>null){
    const root={fileonautLocale:"en"};
    const memory=new Map();
    const doc={addEventListener(){},querySelector(){return null;},hidden:false};
    const panels={};
    const boot=new Function("globalThis","document","readPreference","savePreference",
        "byId","explorerInvoke","dualPane","queueRunning","window","explorerPanels","activePage",
        source.replace("return {commands,",
            "return {changed,reselect,history,refresh,byteCount,commands,"));
    boot(root,doc,(k,v)=>memory.get(k)||v,(k,v)=>memory.set(k,v),
        id=>id==="explorer-view"?{hidden:false}:null,invoke,true,false,root,panels,"explorer");
    return {api:root.fwDesk,panels};
}
const path="C:/Docs";
const f={path:path+"/a",name:"a",kind:"file",bytes:25,modified:77};
const b={...f,name:"b",path:path+"/b"};
test("unchanged files survive reorder and replacement clears selection",()=>{
    const {api}=setup();
    assert.equal(api.changed([f,b],[b,f]),false);
    for(const edit of [{modified:99},{bytes:75},{kind:"directory"},{path:"E:/a"}]){
        const n={...f,...edit};
        assert.equal(api.changed([f],[n]),true);
        assert.equal(api.reselect(f,new Map([[n.path,n]])),null);
    }
});
test("one refresh retains selection and scroll, a late reply cannot replace a new folder",async()=>{
    let resolve;
    const {api}=setup(command=>command==="folder_changed"?Promise.resolve(true):new Promise(done=>{resolve=done;}));
    let count=0;
    const p={current:path,element:{hidden:false,querySelector:()=>null},allEntries:[f],skipped:0,
        marked:new Set([f]),selected:f,anchor:f,list:{scrollTop:65,contains:()=>false},
        fwRefresh(){count++;this.list.scrollTop=0;}};
    const next={...f};
    const work=api.refresh(p);
    await new Promise(setImmediate);
    resolve({path,entries:[next,b],skipped:0});
    await work;
    assert.equal(count,1);
    assert.equal(p.selected,next);
    assert.equal(p.list.scrollTop,65);
    const late=api.refresh(p);
    await new Promise(setImmediate);
    p.current="E:/Other";
    resolve({path,entries:[],skipped:0});
    await late;
    assert.equal(count,1);
    assert.equal(p.allEntries.length,2);
});
test("history is bounded and excludes failed jobs and paths",async()=>{
    const {api}=setup(async(name,{id})=>{
        assert.equal(name,"fw_last_copy");
        return [Number(id),2];
    });
    for(let i=1;i<=53;i++){
        await api.finished({state:"completed",action:"copy",id:String(i),source:f.path});
    }
    await api.finished({state:"incomplete",action:"copy",id:"54"});
    assert.equal(api.history().length,50);
    assert.equal(api.history()[0].bytes,53);
    assert.equal(JSON.stringify(api.history()).includes(f.path),false);
});
test("drag never removes a pinned tab or a tab refused by its destination",async()=>{
    const {api}=setup();
    const from={current:path},to={current:"E:/"};
    let accepted=false,removed=0;
    api.bind(from,{has:()=>true,detach(){removed++;}});
    api.bind(to,{receive:()=>accepted});
    const tab={path,pinned:false};
    const drop=()=>to.fwTabs.drop({panel:from,tab});
    await drop();
    assert.equal(removed,0);
    accepted=true;
    tab.pinned=true;
    await drop();
    assert.equal(removed,0);
    tab.pinned=false;
    await drop();
    assert.equal(removed,1);
});
test("file commands depend on the other pane and the selected item type",()=>{
    const {api,panels}=setup();
    const items=[];
    const add=(_,name)=>items.push(name);
    panels.left={selected:f};
    panels.right={current:"E:/",allEntries:[{...f,path:"E:/a"}]};
    api.commands(panels.left,add);
    assert.deepEqual(items,["Apps using this file","Compare with destination"]);
    panels.left.selected={...f,kind:"directory"};
    api.commands(panels.left,add);
    assert.equal(items.at(-1),"Show folder size");
});
test("capacity estimates reject imprecise readings and preserve decimal byte strings",()=>{
    const {api}=setup();
    assert.equal(api.byteCount("9007199254740993")-api.byteCount("9007199254740992"),1n);
    for(const input of [-1,1.25,null,Number.MAX_SAFE_INTEGER+1,"","-3"])assert.throws(()=>api.byteCount(input));
    assert.equal(api.volumeRoot("d:/Dest"),"D:\\");
    assert.equal(api.volumeRoot("D:relative"),null);
    assert.equal(api.volumeRoot("\\\\server\\share"),null);
});

test("clean watcher skips enumeration, failed reads retry and unsupported watches fall back",async()=>{
    let reads=0, redraws=0;
    const signals=[false,true,false,false,null];
    const {api}=setup(async(command)=>{
        if(command==="folder_changed"){
            const dirty=signals.shift();
            if(dirty===null)throw Error("unsupported");
            return dirty;
        }
        assert.equal(command,"list_directory");
        if(++reads===1)throw Error("device busy");
        return {path,entries:[f],skipped:0};
    });
    const p={current:path,element:{hidden:false,querySelector:()=>null},allEntries:[f],skipped:0,
        fwRefresh(){redraws++;}};
    for(const expected of [0,1,2,2,3]){
        await api.refresh(p);
        assert.equal(reads,expected);
        assert.equal(redraws,0);
    }
});
