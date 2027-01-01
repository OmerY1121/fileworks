"use strict";
// Export the exact UI symbol to the formats consumed by Tauri and NSIS.
// Node and ImageMagick 7 are needed only when regenerating checked-in icons.
const {execFileSync} = require("node:child_process");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const desktop = path.resolve(__dirname, "../desktop");
const ui = path.join(desktop, "ui");
const icons = path.join(desktop, "src-tauri/icons");
const source = fs.readFileSync(path.join(ui, "icons.js"), "utf8");
const region = source.match(/^\s*brand:\s*\[([\d, ]+)\]/m);
assert.ok(region, "Expected a brand symbol in classic-dock.png");
const [x, y, w, h] = region[1].split(",").map(Number);
const side = Math.max(w, h);
const sizes = [16, 20, 24, 32, 40, 48, 64, 80, 96, 128, 256];
const pngs = sizes.map(size => execFileSync("magick", [
    path.join(ui, "classic-dock.png"), "-crop", w+"x"+h+"+"+x+"+"+y, "+repage",
    "-gravity", "center", "-background", "none", "-extent", side+"x"+side,
    "-filter", "Lanczos", "-resize", size+"x"+size,
    "-channel", "Alpha", "-fx", "u.a < 0.01 ? 0 : u.a", "+channel",
    "-background", "black", "-alpha", "background", "-strip", "PNG32:-"
]));
const directory = Buffer.alloc(6 + 16 * sizes.length);
directory.writeUInt16LE(1, 2);
directory.writeUInt16LE(sizes.length, 4);
let offset = directory.length;
for (const [i, size] of sizes.entries()) {
    const at = 6 + 16 * i;
    directory[at] = directory[at+1] = size === 256 ? 0 : size;
    directory.writeUInt16LE(1, at+4);
    directory.writeUInt16LE(32, at+6);
    directory.writeUInt32LE(pngs[i].length, at+8);
    directory.writeUInt32LE(offset, at+12);
    offset += pngs[i].length;
}
fs.mkdirSync(icons, {recursive:true});
fs.writeFileSync(path.join(icons, "icon.ico"), Buffer.concat([directory, ...pngs]));
for (const size of [32, 128, 256]) {
    fs.writeFileSync(path.join(icons, size+"x"+size+".png"), pngs[sizes.indexOf(size)]);
}
fs.writeFileSync(path.join(icons, "icon.png"), pngs.at(-1));
fs.writeFileSync(path.join(ui, "fileonaut-mark.png"), pngs[sizes.indexOf(128)]);
