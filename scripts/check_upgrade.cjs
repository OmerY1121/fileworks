"use strict";

// Read-only compatibility check for the 0.10.4 Windows updater. Never runs the installer.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");

const baseline = process.argv[3] === "--baseline";
assert(process.argv[2] && (process.argv.length === 3 || (baseline && process.argv.length === 4)),
    "Usage: node scripts/check_upgrade.cjs DIRECTORY [--baseline]");
const root = path.resolve(process.argv[2]);
const version = baseline ? "0.10.4" : fs.readFileSync(path.join(__dirname, "../VERSION"), "utf8").trim();
const expectedChannel = baseline ? "beta" : "stable";
assert(/^\d+\.\d+\.\d+$/.test(version));
if (!baseline) {
    const [major, minor, patch] = version.split(".").map(Number);
    assert(major > 0 || minor > 10 || (minor === 10 && patch > 4), "Expected an upgrade from 0.10.4");
}

const file = name => path.join(root, name);
const manifestName = baseline ? "FileWorks-update.json" : "Fileonaut-update.json";
const installerName = baseline ? "FileWorks-setup.exe" : "Fileonaut-setup.exe";
const size = fs.statSync(file(installerName)).size;
assert(size > 0 && size <= 512 * 1024 ** 2);
assert(fs.statSync(file(manifestName)).size <= 16 * 1024);
const record = fs.readFileSync(file(manifestName));
const {manifest, signature} = JSON.parse(record);
const hash = data => crypto.createHash("sha256").update(data).digest("hex");
const expected = {
    schema: 1, product: "com.fileworks.desktop", version, channel: expectedChannel,
    target: "windows-x86_64-nsis", bytes: size, sha256: hash(fs.readFileSync(file(installerName)))
};
assert.deepEqual(manifest, expected, "Unexpected update metadata or installer hash");
assert(/^[0-9a-f]{128}$/i.test(signature));
// Use the original public key even if a newer build has added trusted keys.
const publicKey = crypto.createPublicKey({
    key: Buffer.from("302a300506032b6570032100" +
        "533ea172f68b7409c6f5b31c2602b1e2ba8df9d6f9909da41f4d776c3fa30535", "hex"),
    format: "der", type: "spki"
});
const payload = Buffer.from("FileWorks update manifest v1\0" + JSON.stringify(expected));
assert(crypto.verify(null, payload, publicKey, Buffer.from(signature, "hex")), "Update signature not trusted by the original key");
const sums = fs.readFileSync(file("SHA256SUMS.txt"), "utf8").trim().split(/\r?\n/);
const assets = [[installerName, expected.sha256], [manifestName, hash(record)]];
if (!baseline) {
    for (const [legacy, digest] of [["FileWorks-setup.exe", expected.sha256], ["FileWorks-update.json", hash(record)]]) {
        assert.equal(hash(fs.readFileSync(file(legacy))), digest, "0.10.4 asset mismatch: " + legacy);
        assets.push([legacy, digest]);
    }
}
for (const [name, digest] of assets) {
    const lines = sums.filter(line => line.trim().split(/\s+/).at(-1) === name);
    assert.equal(lines.length, 1, "Expected one checksum for " + name);
    assert.equal(lines[0].trim().split(/\s+/)[0].toLowerCase(), digest);
}
console.log("Verified Windows x64 update files:", version, expectedChannel, expected.sha256);
