// Produce a separate deployable site only after the stable assets have been published.
"use strict";
const fs = require("node:fs");
const path = require("node:path");
const assert = require("node:assert/strict");
const crypto = require("node:crypto");
const {execFileSync} = require("node:child_process");
const root = path.resolve(__dirname,"..");
const version = "1.0.0";
const repo = "OmerY1121/fileworks-releases";
const base = "https://github.com/" + repo + "/releases/download/v" + version + "/";
const exe = "Fileonaut-setup.exe";
const checks = ["SHA256SUMS.txt","Fileonaut-update.json"];
const required = [exe,...checks,"FileWorks-setup.exe","FileWorks-update.json"];

function confirmRelease(record, folder) {
    assert.equal(record.tag_name, "v" + version);
    assert.equal(record.draft, false);
    assert.equal(record.prerelease, false);
    for (const name of required) {
        const matches = record.assets.filter(a => a.name === name);
        assert.equal(matches.length, 1, name);
        const asset = matches[0];
        assert.equal(asset.state,"uploaded");
        assert.equal(asset.browser_download_url, base + name);
        const bytes = fs.readFileSync(path.join(folder,name));
        assert.equal(asset.size, bytes.length);
        assert.equal(asset.digest, "sha256:" + crypto.createHash("sha256").update(bytes).digest("hex"));
    }
}

function render(source,tr) {
    const status = tr ? "Windows yayıncı imzası ve dosya özeti doğrulandı." :
        "Windows publisher signature and checksum verified.";
    const hrefs = checks.map(name=>'<a href="' + base + name + '">' + name + '</a>').join(' · ');
    const html = source.replace("form-action 'none'", "form-action https://github.com https://release-assets.githubusercontent.com")
        .replace(/<p id="availability">[^<]*<\/p>/, '<p id="availability">' + status + '</p>')
        .replace('<form id="release-download-form"', '<form action="' + base + exe + '" id="release-download-form"')
        .replace('type="submit" disabled','type="submit"')
        .replace(/id="verification">[^<]*<\/div>/, 'id="verification">' + hrefs + '</div>');
    for (const fragment of [status,hrefs,base+exe,'type="checkbox" required',"form-action https://github.com"]) {
        assert(html.includes(fragment),fragment);
    }
    assert(!html.includes(' disabled'));
    return html;
}

function build() {
    assert(process.platform === "win32", "Use Windows to check Authenticode trust");
    const [, , folder, output, thumb] = process.argv;
    assert(folder && output && /^[a-fA-F0-9]{40}$/.test(thumb || ""),
        "Usage: node scripts/prepare_website.cjs candidate NEW_DIRECTORY EXPECTED_CERT_THUMBPRINT");
    assert(!fs.existsSync(output),"Choose a new output directory");
    assert.equal(fs.readFileSync(path.join(root,"VERSION"),"utf8").trim(),version);
    execFileSync(process.execPath,[path.join(__dirname,"check_upgrade.cjs"),folder],{stdio:"inherit"});
    const script = `
        $ErrorActionPreference = 'Stop'
        $sig = Get-AuthenticodeSignature -LiteralPath $env:FILEONAUT_INSTALLER
        if ($sig.Status -ne 'Valid' -or $sig.SignatureType -ne 'Authenticode' -or
            $sig.SignerCertificate.Thumbprint -ne $env:FILEONAUT_PUBLISHER) { throw 'Publisher signature mismatch' }
    `;
    execFileSync("powershell.exe",["-NoProfile","-NonInteractive","-Command",script],{
        env:{...process.env, FILEONAUT_INSTALLER:path.resolve(folder,exe),FILEONAUT_PUBLISHER:thumb}
    });
    const response = execFileSync("gh",["api","repos/"+repo+"/releases/tags/v"+version]);
    confirmRelease(JSON.parse(response),folder);
    const site = path.join(root,"website");
    const pages = ["index.html","download.html","tr/index.html","tr/download.html"];
    const ready = pages.map(p=>render(fs.readFileSync(path.join(site,p),"utf8"),p.startsWith("tr/")));
    const headers = fs.readFileSync(path.join(site,"_headers"),"utf8")
        .replace("form-action 'self'","form-action https://github.com https://release-assets.githubusercontent.com");
    assert(headers.includes("form-action https://github.com"));
    fs.cpSync(site,output,{recursive:true,errorOnExist:true,force:false});
    pages.forEach((page,i)=>fs.writeFileSync(path.join(output,page),ready[i]));
    fs.writeFileSync(path.join(output,"_headers"),headers);
    fs.writeFileSync(path.join(output,"robots.txt"),"User-agent: *\nAllow: /\n");
}
if (require.main === module) build();
module.exports = {confirmRelease,render};
