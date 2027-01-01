"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const icons = path.resolve(__dirname, "../src-tauri/icons");

function readIcons() {
    const ico = fs.readFileSync(path.join(icons, "icon.ico"));
    const sizes = [16, 20, 24, 32, 40, 48, 64, 80, 96, 128, 256];
    assert.equal(ico.readUInt32LE(0), 65536, "Invalid Windows icon header");
    assert.equal(ico.readUInt16LE(4), sizes.length);
    const images = new Map();
    let offset = 6 + sizes.length * 16;
    for (const [i, size] of sizes.entries()) {
        const entry = 6 + i * 16;
        assert.equal(ico[entry] || 256, size);
        assert.equal(ico[entry+1] || 256, size);
        assert.equal(ico.readUInt16LE(entry+6), 32);
        assert.equal(ico.readUInt32LE(entry+12), offset);
        const end = offset + ico.readUInt32LE(entry+8);
        const png = ico.subarray(offset, end);
        assert.equal(png.subarray(0, 8).toString("hex"), "89504e470d0a1a0a");
        assert.equal(png.readUInt32BE(16), size);
        assert.equal(png.readUInt32BE(20), size);
        assert.equal(png[25], 6, "Expected RGBA");
        images.set(size, png);
        offset = end;
    }
    assert.equal(offset, ico.length);
    return images;
}

function checkEmbedded(file) {
    const binary = fs.readFileSync(file);
    for (const [size, png] of readIcons()) {
        assert.ok(binary.includes(png), path.basename(file) + " lacks the " + size + " px icon");
    }
}

module.exports = {readIcons, checkEmbedded};
