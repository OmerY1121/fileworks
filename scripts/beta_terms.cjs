// Export exactly the reviewed text embedded in the candidate.
const fs = require("node:fs");
const vm = require("node:vm");
const source = fs.readFileSync("desktop/ui/legal.js", "utf8");
const terms = vm.runInNewContext(source + "\nfileWorksLegal", {}, {timeout: 1000});
const lines = ["# FileWorks " + fs.readFileSync("VERSION", "utf8").trim()];
for (const locale of ["tr", "en"]) {
    lines.push("## " + locale.toUpperCase());
    for (const [title, paragraphs] of terms[locale]) lines.push("### " + title, ...paragraphs);
}
fs.writeFileSync("distribution/TERMS.md", lines.join("\n\n") + "\n", {flag: "wx"});
