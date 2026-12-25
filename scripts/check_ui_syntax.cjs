"use strict";
// Browser scripts are parsed separately and never executed.
const fs = require("node:fs");
const vm = require("node:vm");
const files = process.argv.slice(2);
if (!files.length) {
    console.error("No frontend scripts found.");
    process.exitCode = 1;
}
let passed = 0;
for (const filename of files) {
    try {
        new vm.Script(fs.readFileSync(filename, "utf8"), {filename});
        passed++;
    } catch (error) {
        console.error(error.stack || error);
        process.exitCode = 1;
    }
}
console.log("Frontend syntax: " + passed + "/" + files.length);
