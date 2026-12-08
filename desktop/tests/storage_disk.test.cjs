"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
require("../ui/storage_disk.js");
const { formatBytes, createSession, scopeRequest, PAGE_SIZE } = globalThis.FileWorksStorageDisk;
const deferred = () => {
    let resolve, reject;
    const promise = new Promise((a, b) => { resolve = a; reject = b; });
    return { promise, resolve, reject };
};
const report = (jobId, complete = true) => ({ jobId, complete, completion: complete ? "Finished" : "EntryLimitReached", root: "/data" });

test("disk byte formatter retains integer precision and handles missing values", () => {
    assert.equal(formatBytes("0"), "0 B");
    assert.equal(formatBytes("1024"), "1.0 KiB");
    assert.equal(formatBytes("9007199254740993"), "8.0 PiB");
    assert.equal(formatBytes("18446744073709551615"), "16.0 EiB");
    for (const invalid of [null, 123, "-1", "1e6", ""]) assert.equal(formatBytes(invalid), "Unavailable");
});
test("scope requests preserve numeric indices and page limit", () => {
    assert.equal(PAGE_SIZE, 50);
    assert.deepEqual(scopeRequest("scan-1", 0, false, 50), { jobId: "scan-1", scope: 0, directories: false, offset: 50, limit: 50 });
    assert.equal(scopeRequest("scan-1", null, true, 0).scope, null);
});
test("scan invokes exact IPC contract and publishes completed report", async () => {
    const session = createSession(async (command, args) => {
        assert.equal(command, "storage_scan_directory");
        assert.deepEqual(args, { jobId: "id1", root: "C:\\Data " });
        return report("id1");
    }, () => "id1");
    const phases = [];
    session.subscribe(state => phases.push(state.phase));
    assert.equal(await session.scan("C:\\Data "), true);
    assert.deepEqual(phases, ["scanning", "ready"]);
    assert.equal(session.snapshot().report.complete, true);
});
test("incomplete scan is explicitly labelled partial", async () => {
    const session = createSession(async () => report("id", false), () => "id");
    await session.scan("/data");
    assert.equal(session.snapshot().report.complete, false);
    assert.match(session.snapshot().message, /partial/);
});
test("invalid input and overlapping scans never invoke a second scan", async () => {
    const pending = deferred(); let calls = 0;
    const session = createSession(() => { calls++; return pending.promise; }, () => "id");
    assert.equal(await session.scan(" "), false);
    assert.equal(await session.scan("/bad\0path"), false);
    const run = session.scan("/data");
    assert.equal(await session.scan("/other"), false);
    assert.equal(await session.clear(), false);
    assert.equal(calls, 1);
    pending.resolve(report("id")); await run;
});
test("cancellation stays pending until backend scan actually stops", async () => {
    const pending = deferred();
    const session = createSession((command, args) => {
        if (command === "storage_scan_directory") return pending.promise;
        assert.equal(command, "storage_cancel_scan"); assert.equal(args.jobId, "id");
        return Promise.resolve(true);
    }, () => "id");
    const run = session.scan("/data");
    assert.equal(await session.cancel(), true);
    assert.equal(session.snapshot().phase, "cancelling");
    assert.equal(await session.scan("/other"), false);
    pending.reject("Storage scan cancelled");
    assert.equal(await run, false);
    assert.equal(session.snapshot().phase, "idle");
    assert.match(session.snapshot().message, /cancelled/);
});
test("late cancellation response cannot overwrite a newer scan", async () => {
    const first = deferred(), cancellation = deferred(); let index = 0;
    const session = createSession((command, args) => command === "storage_cancel_scan" ? cancellation.promise : args.jobId === "id1" ? first.promise : Promise.resolve(report(args.jobId)), () => `id${++index}`);
    const run = session.scan("/data"); const cancel = session.cancel();
    first.resolve(report("id1")); await run;
    await session.scan("/other");
    cancellation.resolve(false); await cancel;
    assert.equal(session.snapshot().jobId, "id2");
    assert.equal(session.snapshot().phase, "ready");
});
test("rejected cancellation leaves running scan available for retry", async () => {
    const pending = deferred();
    const session = createSession(command => command === "storage_scan_directory" ? pending.promise : Promise.reject("busy"), () => "id");
    const run = session.scan("/data");
    assert.equal(await session.cancel(), false);
    assert.equal(session.snapshot().phase, "scanning");
    pending.resolve(report("id")); await run;
});
test("clear preserves report on backend refusal and removes it only on success", async () => {
    let accepted = false;
    const session = createSession(async (command, args) => {
        if (command === "storage_scan_directory") return report(args.jobId);
        assert.equal(command, "storage_clear_scan"); assert.equal(args.jobId, "id"); return accepted;
    }, () => "id");
    await session.scan("/data");
    assert.equal(await session.clear(), false);
    assert.equal(session.snapshot().phase, "ready");
    accepted = true;
    assert.equal(await session.clear(), true);
    assert.equal(session.snapshot().report, null);
});
test("failed or mismatched scan never publishes a report; detached listeners stop receiving updates", async () => {
    let notified = 0;
    const session = createSession(async () => report("wrong-id"), () => "id");
    const unsubscribe = session.subscribe(() => notified++); unsubscribe();
    assert.equal(await session.scan("/data"), false);
    assert.equal(session.snapshot().report, null);
    assert.equal(notified, 0);
});

test("byte formatting bounds oversized IPC values before BigInt conversion",()=>{
    assert.equal(formatBytes("9".repeat(10000)),"Unavailable");
    assert.equal(formatBytes((1n<<128n).toString()),"Unavailable");
    assert.notEqual(formatBytes(((1n<<128n)-1n).toString()),"Unavailable");
});

test("directory handoff preserves literal paths and accepts only idle or ready sessions", () => {
    const { canPrefill } = globalThis.FileWorksStorageDisk;
    for (const phase of ["idle", "ready"]) {
        assert.equal(canPrefill("C:\\Data ", { phase }), true);
    }
    for (const phase of ["scanning", "cancelling", "clearing", "mutating", "unknown"]) {
        assert.equal(canPrefill("/data", { phase }), false);
    }
    for (const path of [null, "", " ", "a\0b", 123]) {
        assert.equal(canPrefill(path, { phase: "idle" }), false);
    }
});
test("unmounted disk panel cannot accept a directory handoff", () => {
    assert.equal(globalThis.FileWorksStorageDisk.prefill("/data"), false);
});
