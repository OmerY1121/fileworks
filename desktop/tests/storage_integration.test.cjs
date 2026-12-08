"use strict";
const test=require("node:test"),assert=require("node:assert/strict"),fs=require("node:fs"),path=require("node:path"),vm=require("node:vm");
const root=path.join(__dirname,"../.."),ui=path.join(root,"desktop/ui");
const source=name=>fs.readFileSync(path.join(ui,name),"utf8");
const scripts=[...source("index.html").matchAll(/<script src="(storage_\w+\.js)" defer><\/script>/g)].map(m=>m[1]);
test("every Storage frontend IPC command is registered in the real Tauri handler",()=>{
    const rust=fs.readFileSync(path.join(root,"desktop/src-tauri/src/main.rs"),"utf8");
    const registered=new Set([...rust.matchAll(/\b(storage_\w+)\s*,/g)].map(m=>m[1]));
    const used=new Set(scripts.flatMap(file=>[...source(file).matchAll(/["'](storage_\w+)["']/g)].map(m=>m[1])));
    // Two existing modules construct command names from whitelisted variants.
    for(const kind of ["group","copy","path"])used.add(`storage_duplicate_${kind}_page`);
    for(const kind of ["track","refresh","associate"])used.add(`storage_passport_${kind}`);
    assert.equal(used.size,45);for(const cmd of used)assert.ok(registered.has(cmd),`${cmd} is not registered`);
});
test("all nine feature renderers register exactly once in actual HTML loading order",()=>{
    const ids=[];const ctx=vm.createContext({document:{getElementById:()=>null},window:{}});
    vm.runInContext(source(scripts[0]),ctx);const studio=ctx.FileWorksStorageStudio;
    ctx.FileWorksStorageStudio={registerPanel(id,fn){assert.equal(typeof fn,"function");ids.push(id);}};
    for(const file of scripts.slice(1))vm.runInContext(source(file),ctx,{filename:file});
    assert.deepEqual([...ids].sort(),Array.from(studio.panelIds()).sort());
});
