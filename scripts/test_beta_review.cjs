// node scripts/test_beta_review.cjs
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const source = fs.readFileSync("desktop/ui/legal.js", "utf8");
const published = vm.runInNewContext(source + "\nfileWorksLegal", {}, {timeout:1000});
for (const [locale, closure] of [["tr", "talebiniz kapandıktan 90 gün sonra"],
    ["en", "90 days after your request is closed"]]) {
    const privacy = published[locale][1][1];
    const local = locale === "tr" ? "bilgisayarınızda işlenir" : "processed on your computer";
    const noUpload = locale === "tr" ? "lisans sunucusuna gönderilmez" : "never sent to the licence server";
    assert.ok(privacy[0].includes(local) && privacy[0].includes(noUpload));
    assert.ok(privacy.some(line => line.includes("Gmail") && line.includes(
        locale === "tr" ? "göndermeyin" : "Do not send")));
    const scope = locale === "tr" ? "yalnızca lisans doğrulaması" : "only to verify licences";
    const payload = locale === "tr" ? "ortak beta başlangıç zamanını" : "shared beta start time";
    assert.ok(privacy.some(line => line.includes("Cloudflare") && line.includes(scope)));
    assert.ok(privacy.some(line => line.includes(payload) && line.includes("IP")));
    assert.ok(privacy.some(line => line.includes(closure) && line.includes("GitHub")));
    assert.ok(privacy.some(line => line.includes("Cloudflare D1") && line.includes("7 ")));
}
for (const locale of ["tr", "en"]) {
    assert.equal(published[locale].length, 3);
    for (const section of [0, 1]) {
        const line = published[locale][section][1][0];
        assert.ok(line.includes("fileworks.support@gmail.com") && line.includes("(Türkiye)"));
    }
}
assert.doesNotMatch(source, /draft|taslak|\{\{/i);
require("node:child_process").execFileSync(process.execPath, ["scripts/beta_terms.cjs", "--check"]);
console.log("Bilingual beta notice checks passed");
