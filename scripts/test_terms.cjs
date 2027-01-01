// node scripts/test_terms.cjs
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const source = fs.readFileSync("desktop/ui/legal.js", "utf8");
const published = vm.runInNewContext(source + "\nfileonautLegal", {}, {timeout:1000});
for (const [locale, closure] of [["tr", "talebiniz kapandıktan 90 gün sonra"],
    ["en", "90 days after your request is closed"]]) {
    const privacy = published[locale][1][1];
    const terms = published[locale][0][1].join(" ");
    assert.ok(terms.includes(locale === "tr" ? "GitHub sürümü ücretsizdir" : "free on GitHub"));
    assert.doesNotMatch(terms, /\d+[.,]\d{2}\b/);
    assert.ok(terms.includes(locale === "tr" ? "mağazada gösterilen tutar" : "price shown at checkout"));
    assert.ok(terms.includes(locale === "tr" ? "tek seferlik" : "one-time"));
    assert.ok(terms.includes("Microsoft Store") && terms.includes("OmerY1121"));
    assert.ok(privacy[0].includes("OmerY1121"));
    const local = locale === "tr" ? "bilgisayarınızda işlenir" : "processed on your computer";
    const noUpload = locale === "tr" ? "Fileonaut tarafından yüklenmez" : "never uploaded by Fileonaut";
    assert.ok(privacy[0].includes(local) && privacy[0].includes(noUpload));
    assert.ok(privacy.some(line => line.includes("Gmail") && line.includes(
        locale === "tr" ? "göndermeyin" : "Do not send")));
    assert.ok(privacy.some(line => line.includes(closure) && line.includes("GitHub")));
}
for (const locale of ["tr", "en"]) {
    assert.equal(published[locale].length, 2);
    assert.match(published[locale][0][1][0],locale === "tr" ? /süre sınırı olmadan/ : /without a time limit/);
    for (const section of [0, 1]) {
        const line = published[locale][section][1][0];
        assert.ok(line.includes("fileworks.support@gmail.com") && line.includes("(Türkiye)"));
    }
}
assert.doesNotMatch(source, /beta|cloudflare|licence server|lisans sunucusu|draft|taslak|\{\{/i);
require("node:child_process").execFileSync(process.execPath, ["scripts/export_terms.cjs", "--check"]);
console.log("Bilingual notice checks passed");
