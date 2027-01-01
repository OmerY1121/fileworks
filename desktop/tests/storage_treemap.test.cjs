"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
require("../ui/storage_disk.js");
require("../ui/storage_treemap.js");
const { request, validateMap, percent, createNavigator } = globalThis.FileonautStorageTreemap;
const ready = jobId => ({ phase: "ready", jobId });
const deferred = () => { let resolve, reject; const promise = new Promise((a,b) => { resolve=a; reject=b; }); return { promise, resolve, reject }; };
const tick = () => new Promise(resolve => setImmediate(resolve));
function report(scope = null, complete = true) {
    return { directoryIndex: scope, displayRoot: scope === null ? "/data" : "/data/child", complete, logicalBytes: "4096", totalEntries: 4, zeroSizeEntries: 1, groupedEntries: 2,
        categories: [{ category: "Document", logicalBytes: "4096", fileCount: "3" }], tiles: [
            { kind: "Directory", directoryIndex: 0, fileIndex: null, name: "child", displayPath: "/data/child", category: null, logicalBytes: "2048", entryCount: 1, rect: { x: 0, y: 0, width: .5, height: 1 } },
            { kind: "Other", directoryIndex: null, fileIndex: null, name: null, displayPath: null, category: null, logicalBytes: "2048", entryCount: 2, rect: { x: .5, y: 0, width: .5, height: 1 } }
        ] };
}
function setup(invoke, initial = ready("a")) {
    let state = initial; const listeners = new Set(), updates = [];
    const session = { snapshot: () => state, subscribe(fn) { listeners.add(fn); return () => listeners.delete(fn); } };
    const nav = createNavigator(invoke, session, next => updates.push(next));
    return { nav, updates, latest: () => updates.at(-1), set(next) { state = next; for (const fn of listeners) fn(state); }, listeners };
}
test("treemap requests use exact IPC fields and bounded tile limits", () => {
    assert.deepEqual(request("a", 0, 256), { jobId:"a", scope:0, maxTiles:256 });
    for (const [scope,limit] of [[-1,64],[1.5,64],[null,257],[null,0]]) assert.throws(() => request("a",scope,limit));
});
test("valid map preserves grouped and zero-size entries", () => { const map = report(); assert.equal(validateMap(map,null,64),map); });
test("invalid rectangle, index, scope and inconsistent totals are rejected", () => {
    for (const change of [m => m.tiles[0].rect.x = .8, m => m.tiles[0].rect.width = NaN, m => m.tiles[0].directoryIndex = -1, m => m.directoryIndex = 4, m => m.logicalBytes = "5", m => m.groupedEntries = 4, m => m.zeroSizeEntries = 0, m => m.categories[0].fileCount = 2]) {
        const map = report(); change(map); assert.throws(() => validateMap(map,null,64), /Invalid treemap response/);
    }
});
test("percentages retain large integer precision and handle empty scopes", () => { assert.equal(percent("9007199254740993","18014398509481986"),"50.0%"); assert.equal(percent("1","0"),"—"); });
test("no scan means no IPC; ready scan loads root and allows indexed navigation", async () => {
    const calls=[]; const s=setup(async (cmd,args) => { calls.push([cmd,args]); return report(args.scope); },{phase:"idle",jobId:null});
    assert.equal(calls.length,0); s.set(ready("a")); await tick();
    assert.equal(await s.nav.open(99),false); assert.equal(await s.nav.open(0),true);
    assert.deepEqual(s.latest().stack,[0]); assert.equal(await s.nav.back(),true); assert.deepEqual(s.latest().stack,[]);
    assert.deepEqual(calls.map(([cmd,args])=>[cmd,args.scope]),[["storage_treemap",null],["storage_treemap",0],["storage_treemap",null]]);
});
test("limit changes reload current scope without a new scan", async () => {
    const calls=[]; const s=setup(async (cmd,args)=>{calls.push(args);return report(args.scope);}); await tick(); await s.nav.open(0);
    assert.equal(await s.nav.setLimit(128),true); assert.deepEqual(calls.at(-1),{jobId:"a",scope:0,maxTiles:128}); assert.equal(await s.nav.setLimit(257),false);
});
test("partial and empty reports remain explicit", async () => {
    const s=setup(async ()=>({...report(null,false), logicalBytes:"0",tiles:[],categories:[],totalEntries:2,zeroSizeEntries:2,groupedEntries:0})); await tick();
    assert.match(s.latest().message,/partial/); assert.equal(s.latest().map.tiles.length,0);
});
test("replacement scan ignores late result and loads latest job without overlap", async () => {
    const first=deferred(); const calls=[]; const s=setup((cmd,args)=>{calls.push(args.jobId);return args.jobId==="a"?first.promise:Promise.resolve({...report(),displayRoot:"/new"});});
    assert.equal(await s.nav.refresh(),false); s.set({phase:"scanning",jobId:"b"}); s.set(ready("b")); assert.deepEqual(calls,["a"]);
    first.resolve(report()); await tick(); assert.deepEqual(calls,["a","b"]); assert.equal(s.latest().map.displayRoot,"/new"); assert.equal(s.updates.some(u=>u.map?.displayRoot==="/data"),false);
});
test("failed navigation preserves previous scope and permits retry", async () => {
    let fail=true; const s=setup(async (cmd,args)=>{if(args.scope!==null&&fail)throw Error("busy");return report(args.scope);}); await tick();
    assert.equal(await s.nav.open(0),false); assert.deepEqual(s.latest().stack,[]); assert.match(s.latest().message,/busy/); fail=false; assert.equal(await s.nav.open(0),true);
});
test("disposal and cleared session suppress late map responses", async () => {
    const first=deferred(), s=setup(()=>first.promise); s.set({phase:"idle",jobId:null}); first.resolve(report()); await tick(); assert.equal(s.latest().map,null);
    const second=deferred(), t=setup(()=>second.promise); t.nav.dispose(); const n=t.updates.length; second.resolve(report()); await tick(); assert.equal(t.updates.length,n); assert.equal(t.listeners.size,0);
});
