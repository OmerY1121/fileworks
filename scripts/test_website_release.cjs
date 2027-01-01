"use strict";
const assert = require("node:assert/strict");
const {test} = require("node:test");
const crypto = require("node:crypto");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const {render,confirmRelease} = require("./prepare_website.cjs");
for(const name of ["index.html","download.html","tr/index.html","tr/download.html"]) {
    test("activate verified links on " + name, () => {
        const source = fs.readFileSync(path.resolve(__dirname,"../website",name),"utf8");
        const page = render(source,name.startsWith("tr/"));
        assert.match(page, /form action="https:\/\/github.com\/OmerY1121\/fileworks-releases\/releases\/download\/v1\.0\.0\/Fileonaut-setup.exe"/);
        assert.equal(page.split("https://github.com/OmerY1121/fileworks-releases/releases/download/v1.0.0/").length,4);
        assert.equal(page.split("https://github.com/OmerY1121/fileworks/archive/0d789d1411b0956da09eed51788482ce520d7e79.zip").length,2);
        assert(!/disabled|henüz yayımlanmadı|pending release/.test(page));
        assert(page.includes('type="checkbox" required'));
    });
}
test("reject draft, pre-release, wrong tag, missing compatibility assets or wrong digest", t => {
    const dir=fs.mkdtempSync(path.join(os.tmpdir(),"fileonaut-site-"));
    t.after(()=>fs.rmSync(dir,{recursive:true,force:true}));
    const assets=["Fileonaut-setup.exe","Fileonaut-update.json","SHA256SUMS.txt","FileWorks-setup.exe","FileWorks-update.json"].map(name=>{
        fs.writeFileSync(path.join(dir,name),name);
        return {name, size:name.length, state:"uploaded", digest:"sha256:"+crypto.createHash("sha256").update(name).digest("hex"),
            browser_download_url:"https://github.com/OmerY1121/fileworks-releases/releases/download/v1.0.0/"+name};
    });
    const release={assets,tag_name:"v1.0.0",draft:false,prerelease:false};
    confirmRelease(release,dir);
    for(const changes of [{draft:true},{prerelease:true},{tag_name:"v1.0.1"},{assets:assets.slice(0,-1)},
         {assets:[...assets,assets[0]]},{assets:[{...assets[0],browser_download_url:"https://example.com"},...assets.slice(1)]}]){
        assert.throws(()=>confirmRelease({...release,...changes},dir));
    }
    fs.writeFileSync(path.join(dir,assets[0].name),"x".repeat(assets[0].size));
    assert.throws(()=>confirmRelease(release,dir));
});
