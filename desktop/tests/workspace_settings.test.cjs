"use strict";
const test = require("node:test"), assert = require("node:assert/strict");
require("../ui/workspace_settings.js");
require("../ui/storage_disk.js");
const settings = globalThis.FileonautWorkspaceSettings;
function store() { const map = new Map(); return { getItem: k => map.get(k) ?? null, setItem: (k,v) => map.set(k,v) }; }
test("default policy preserves legacy full scan IPC", () => {
    assert.deepEqual(settings.read(store()), settings.defaults());
    assert.equal(settings.scanPreferences(store()), null);
});
test("local preferences persist and reset without backend changes", () => {
    const db=store(); const value={includeHidden:false,excludedDirectoryNames:["node_modules","cache","cache"]};
    settings.save(db,value); assert.deepEqual(settings.scanPreferences(db),{includeHidden:false,excludedDirectoryNames:["node_modules","cache"]});
    settings.save(db,settings.defaults()); assert.equal(settings.scanPreferences(db),null);
});
test("invalid directory names and resource limits are rejected", () => {
    for(const name of ["..",".","a/b","a\\b","C:","cache*","tmp?","x\0y"," x","a\t","é".repeat(128)]) assert.throws(()=>settings.validate({includeHidden:true,excludedDirectoryNames:[name]}));
    assert.throws(()=>settings.validate({includeHidden:true,excludedDirectoryNames:Array(65).fill("a")}));
    assert.throws(()=>settings.parseNames("x".repeat(16385)));
    assert.deepEqual(settings.parseNames(" cache\r\n\n node_modules "),["cache","node_modules"]);
});
test("corrupt preferences are not silently replaced by a wider scan", () => {
    const legacy = {includeHidden:false,excludedDirectoryNames:["private","cache*"]};
    assert.throws(()=>settings.scanPreferences({getItem:()=>JSON.stringify(legacy)}), /Remove/);
    assert.throws(()=>settings.scanPreferences({getItem:()=>"{"}));
    assert.throws(()=>settings.scanPreferences({getItem(){throw Error("unavailable");}}));
});
test("scan sends a snapshot of nondefault preferences and reports filtering", async () => {
    const policy={includeHidden:false,excludedDirectoryNames:["cache"]};
    const session=globalThis.FileonautStorageDisk.createSession(async(cmd,args)=>{
        assert.equal(cmd,"storage_scan_directory"); assert.deepEqual(args.preferences,policy);
        return {jobId:args.jobId,complete:false,completion:"Finished",filteredEntries:2};
    },()=>"id",()=>policy);
    assert.equal(await session.scan("/data"),true);
    assert.match(session.snapshot().message,/2 entries filtered/);
});
test("unavailable policy prevents IPC and retains existing state", async () => {
    const session=globalThis.FileonautStorageDisk.createSession(()=>assert.fail("unexpected IPC"),()=>"id",()=>{throw Error("bad policy");});
    assert.equal(await session.scan("/data"),false); assert.equal(session.snapshot().phase,"idle");
    assert.match(session.snapshot().message,/Review Settings/);
});
test("feedback templates contain only explicit placeholders and validated version", () => {
    assert.match(settings.template("bug","v0.6.0"),/v0.6.0/);
    assert.match(settings.template("feature"),/Proposed improvement/);
    assert.match(settings.template("release","C:\\private"),/Unknown/);
    assert.doesNotMatch(settings.template("release","C:\\private"),/private/);
    assert.throws(()=>settings.template("invalid"));
});
