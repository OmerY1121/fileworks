"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const path = require("node:path");
const fs = require("node:fs");
const os = require("node:os");
const {spawnSync} = require("node:child_process");
const checker = path.resolve(__dirname, "../../scripts/check_ui_syntax.cjs");
const run = (...files) => spawnSync(process.execPath,[checker,...files],{encoding:"utf8"});

test("frontend syntax checker rejects empty input",()=>{
    assert.equal(run().status,1);
});
test("browser scripts are parsed separately without execution",t=>{
    const dir=fs.mkdtempSync(path.join(os.tmpdir(),"fw-check-"));
    t.after(()=>fs.rmSync(dir,{recursive:true,force:true}));
    const file=path.join(dir,"valid file.js");
    fs.writeFileSync(file,'const browserGlobal = window; throw new Error("must not run");');
    const result=run(file,file);
    assert.equal(result.status,0);
    assert.match(result.stdout,/2\/2/);
});
test("frontend syntax checker reports all invalid files",t=>{
    const dir=fs.mkdtempSync(path.join(os.tmpdir(),"fw-check-"));
    t.after(()=>fs.rmSync(dir,{recursive:true,force:true}));
    const files=["invalid1.js","invalid2.js"].map(name=>path.join(dir,name));
    for(const file of files) fs.writeFileSync(file,"const = ;");
    const result=run(...files);
    assert.equal(result.status,1);
    for(const file of files) assert.ok(result.stderr.includes(file));
});
