// Export exactly the bilingual text embedded in the candidate.
const fs = require("node:fs");
const vm = require("node:vm");
const source = fs.readFileSync("desktop/ui/legal.js", "utf8");
const version = fs.readFileSync("VERSION", "utf8").trim();
const revision = version + "-beta." + require("node:crypto").createHash("sha256")
    .update(source.replace(/\r\n/g, "\n")).digest("hex").slice(0, 12);
if (/draft|taslak|\{\{/i.test(source))
    throw Error("Unfinished beta text in desktop/ui/legal.js");
if (!fs.readFileSync("desktop/ui/membership.js", "utf8").includes('version: "' + revision + '"')
    || !fs.readFileSync("desktop/src-tauri/src/membership.rs", "utf8").includes('const TERMS: &str = "' + revision + '";'))
    throw Error("Update the desktop and native notice revision to " + revision);
const terms = vm.runInNewContext(source + "\nfileWorksLegal", {}, {timeout: 1000});
const lines = ["# FileWorks " + version, revision];
for (const locale of ["tr", "en"]) {
    lines.push("## " + locale.toUpperCase());
    for (const [title, paragraphs] of terms[locale]) {
        const literal = value => value.replace(/[&<>]/g, c => ({"&":"&amp;","<":"&lt;",">":"&gt;"})[c])
            .replace(/([\\`*_\[\]~])/g, "\\$1").replace(/\s*\n\s*/g, " ");
        lines.push("### " + literal(title), ...paragraphs.map(literal));
    }
}
if (!process.argv.includes("--check")) {
    fs.writeFileSync("distribution/TERMS.md", lines.join("\n\n") + "\n", {flag: "wx"});
}
