"use strict";
const test=require("node:test"), assert=require("node:assert/strict");
require("../ui/storage_disk.js"); require("../ui/storage_duplicates.js");
const {createSession,validateSummary,validatePage}=globalThis.FileWorksStorageDuplicates;
const report=(id="dup1",complete=true)=>({jobId:id,complete,completion:complete?"Finished":"EntryLimitReached",hashAlgorithm:"BLAKE3",groupCount:1,independentCopies:3,scannedFiles:4,redundantLogicalBytes:"18014398509481986",physicalSavingsGuaranteed:false});
const group={groupIndex:0,logicalBytes:"9007199254740993",independentCopies:3,redundantLogicalBytes:"18014398509481986",contentHash:"abc"};
const copy=(i,paths=1)=>({copyIndex:i,pathCount:paths,firstDisplayPath:`/data/${i}`,logicalBytes:group.logicalBytes});
const ready=(id="dir1",complete=true)=>({phase:"ready",jobId:id,report:{complete}});
function setup(handler,initial=ready()){
    let state=initial, seq=0; const listeners=new Set(), calls=[];
    const dir={snapshot:()=>state,subscribe(fn){listeners.add(fn);return()=>listeners.delete(fn);}};
    const session=createSession(async(cmd,args)=>{calls.push([cmd,args]);return handler?handler(cmd,args):report(args.jobId);},dir,()=>`dup${++seq}`);
    return {session,calls,set(s){state=s;for(const fn of listeners)fn(s);}};
}
const deferred=()=>{let resolve,reject;const promise=new Promise((a,b)=>{resolve=a;reject=b;});return {resolve,reject,promise};};
test("duplicate summary validates identity and exact byte strings",()=>{
    assert.equal(validateSummary(report(),"dup1").redundantLogicalBytes,"18014398509481986");
    for(const change of [{jobId:"other"},{groupCount:-1},{redundantLogicalBytes:12},{physicalSavingsGuaranteed:true},{hashAlgorithm:"SHA1"}])assert.throws(()=>validateSummary({...report(),...change},"dup1"));
});
test("pages validate indices, hardlink path counts and consistent group sizes",()=>{
    assert.equal(validatePage("group",[group],0,1)[0].groupIndex,0);
    assert.equal(validatePage("copy",[copy(0,2),copy(1),copy(2)],0,3,group)[0].pathCount,2);
    assert.deepEqual(validatePage("path",[{pathIndex:0,displayPath:"/a",path:null}],0,1,group)[0].path,null);
    for(const invalid of [{...group,groupIndex:1},{...group,redundantLogicalBytes:"0"},{...group,independentCopies:1}])assert.throws(()=>validatePage("group",[invalid],0,1));
    assert.throws(()=>validatePage("copy",[copy(0,0)],0,1,group));assert.throws(()=>validatePage("group",[],0,1));
});
test("no scan means no duplicate IPC; scan uses current directory id",async()=>{
    const s=setup(null,{phase:"idle",jobId:null,report:null}); assert.equal(await s.session.scan(),false);assert.equal(s.calls.length,0);
    s.set(ready());assert.equal(await s.session.scan(),true);assert.deepEqual(s.calls[0],["storage_scan_duplicates",{jobId:"dup1",directoryJobId:"dir1"}]);
});
test("duplicate page requests use bounded IPC and independent indices",async()=>{
    const s=setup((cmd,args)=>cmd==="storage_scan_duplicates"?report(args.jobId):cmd.includes("group_page")?[group]:cmd.includes("copy_page")?[copy(0,2),copy(1),copy(2)]:[{pathIndex:0,path:"/a",displayPath:"/a"},{pathIndex:1,path:"/b",displayPath:"/b"}]);
    await s.session.scan();const r=s.session.snapshot().report;const g=(await s.session.page("group",r,0))[0],c=(await s.session.page("copy",r,0,g))[0];await s.session.page("path",r,0,g,c);
    assert.deepEqual(s.calls.at(-1),["storage_duplicate_path_page",{jobId:"dup1",directoryJobId:"dir1",offset:0,limit:50,groupIndex:0,copyIndex:0}]);
    await assert.rejects(s.session.page("group",r,-1)); await assert.rejects(s.session.page("copy",r,0,{...g,groupIndex:1}));
});
test("selection counts independent copies and aliases separately, retains one copy and exact bytes",async()=>{
    const {session:s}=setup();await s.scan();const r=s.snapshot().report;
    assert.equal(s.toggle(r,group,copy(0,2),true),true);assert.equal(s.toggle(r,group,copy(1),true),true);assert.equal(s.toggle(r,group,copy(2),true),false);
    assert.deepEqual(s.selection(),{directoryJobId:"dir1",duplicateJobId:"dup1",selections:[[0,0],[0,1]],pathCount:3,logicalBytes:"18014398509481986"});
    assert.equal(s.toggle(r,group,copy(0,2),false),true);assert.equal(s.toggle(r,group,copy(2),true),true);s.clearSelection();assert.equal(s.selection().pathCount,0);
});
test("path limit applies across selections and repeated toggles are idempotent",async()=>{
    const {session:s}=setup();await s.scan();const r=s.snapshot().report;
    assert.equal(s.toggle(r,group,copy(0,4096),true),true);assert.equal(s.toggle(r,group,copy(0,4096),true),true);assert.equal(s.selection().pathCount,4096);assert.equal(s.toggle(r,group,copy(1),true),false);
});
test("incomplete directory or duplicate report prevents cleanup selection",async()=>{
    for(const [dir,complete] of [[ready("dir1",false),true],[ready(),false]]){const {session:s}=setup((cmd,args)=>report(args.jobId,complete),dir);await s.scan();assert.equal(s.toggle(s.snapshot().report,group,copy(0),true),false);}
});
test("new directory invalidates selection and blocks stale report reuse",async()=>{
    const s=setup();await s.session.scan();const r=s.session.snapshot().report;s.session.toggle(r,group,copy(0),true);s.set(ready("dir2"));assert.equal(s.session.snapshot().report,null);assert.equal(s.session.selection().pathCount,0);assert.equal(s.session.toggle(r,group,copy(1),true),false);await assert.rejects(s.session.page("group",r,0));
});
test("stale scan and page responses cannot republish after directory changes",async()=>{
    const d=deferred();const s=setup(()=>d.promise);const pending=s.session.scan();s.set(ready("dir2"));d.resolve(report());assert.equal(await pending,false);assert.equal(s.session.snapshot().report,null);
    const p=deferred();const t=setup((cmd,args)=>cmd==="storage_scan_duplicates"?report(args.jobId):p.promise);await t.session.scan();const page=t.session.page("group",t.session.snapshot().report,0);t.set(ready("dir3"));p.resolve([group]);await assert.rejects(page,/changed/);
});
test("cancel is scoped, blocks concurrent start and waits for actual completion",async()=>{
    const d=deferred(),s=setup((cmd)=>cmd==="storage_scan_duplicates"?d.promise:true);const running=s.session.scan();assert.equal(await s.session.scan(),false);assert.equal(await s.session.cancel(),true);assert.equal(s.session.snapshot().phase,"cancelling");assert.deepEqual(s.calls.at(-1),["storage_cancel_duplicates",{jobId:"dup1"}]);d.reject("Duplicate scan cancelled");assert.equal(await running,false);assert.equal(s.session.snapshot().phase,"idle");
});
test("late cancellation response cannot replace completed report",async()=>{
    const d=deferred(),c=deferred(),s=setup(cmd=>cmd==="storage_scan_duplicates"?d.promise:c.promise);const running=s.session.scan(),cancel=s.session.cancel();d.resolve(report());assert.equal(await running,true);c.resolve(false);assert.equal(await cancel,false);assert.equal(s.session.snapshot().phase,"ready");
});
test("failed clear preserves report and selection; successful clear releases both",async()=>{
    let allow=false;const {session:s}=setup((cmd,args)=>cmd==="storage_scan_duplicates"?report(args.jobId):allow);await s.scan();const r=s.snapshot().report;s.toggle(r,group,copy(0),true);assert.equal(await s.clear(),false);assert.equal(s.snapshot().report,r);assert.equal(s.selection().pathCount,1);allow=true;assert.equal(await s.clear(),true);assert.equal(s.snapshot().report,null);assert.equal(s.selection().pathCount,0);
});
