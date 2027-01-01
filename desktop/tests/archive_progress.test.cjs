"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const source = fs.readFileSync(
    path.join(__dirname, "../ui/archive_progress.js"),
    "utf8"
);

const context = vm.createContext({});

vm.runInContext(source, context);

const api = context.FileonautArchiveProgress;

function harness(call) {
    const timers = new Map();
    const states = [];

    let nextId = 0;

    const monitor = api.createMonitor({
        call,

        publish: state => {
            states.push(state);
        },

        schedule: (callback, delay) => {
            assert.equal(delay, 250);

            const id = ++nextId;

            timers.set(id, callback);

            return id;
        },

        unschedule: id => timers.delete(id)
    });

    function tick() {
        const entry = timers.entries().next().value;

        assert.ok(entry, "No scheduled polling request");

        const [id, callback] = entry;

        timers.delete(id);

        return callback();
    }

    return {
        monitor,
        timers,
        tick,
        latest: () => states.at(-1)
    };
}

test("polls live progress using the correct job identifier", async () => {
    const h = harness(async (command, args) => {
        assert.equal(command, "archive_studio_progress");
        assert.equal(args.jobId, "job-one");

        return {
            status: "running",
            processed_bytes: 64,
            total_bytes: 100,
            percentage: 64
        };
    });

    h.monitor.start("job-one", "create");

    assert.equal(h.latest().running, true);
    assert.equal(h.timers.size, 1);

    await h.tick();

    assert.equal(h.latest().progress.percentage, 64);
    assert.equal(h.latest().progress.processed_bytes, 64);
    assert.equal(h.timers.size, 1);

    h.monitor.finish("job-one", {
        status: "completed",
        percentage: 100
    });

    assert.equal(h.timers.size, 0);
    assert.equal(h.latest().running, false);
});

test("does not overlap progress requests", async () => {
    let resolve;

    const h = harness(() => new Promise(done => {
        resolve = done;
    }));

    h.monitor.start("job-one", "extract");

    const pending = h.tick();

    assert.equal(h.timers.size, 0);

    resolve({ status: "running" });

    await pending;

    assert.equal(h.timers.size, 1);
});

test("recovers from missing jobs and temporary polling failures", async () => {
    let attempt = 0;

    const h = harness(async () => {
        attempt++;

        if (attempt === 1) return null;

        if (attempt === 2) {
            throw new Error("Temporary polling failure");
        }

        return {
            status: "running",
            processed_bytes: 1024,
            percentage: null
        };
    });

    h.monitor.start("job-one", "hash");

    await h.tick();

    assert.equal(h.latest().running, true);

    await h.tick();

    assert.equal(h.latest().running, true);

    await h.tick();

    assert.equal(h.latest().progress.processed_bytes, 1024);
    assert.equal(h.latest().progress.percentage, null);
});

test("waits for confirmed cancellation before marking a job cancelled", async () => {
    const h = harness(async (command, args) => {
        assert.equal(command, "archive_studio_cancel");
        assert.equal(args.jobId, "job-one");

        return true;
    });

    h.monitor.start("job-one", "extract");

    assert.equal(await h.monitor.cancel(), true);

    assert.equal(h.latest().cancelAccepted, true);
    assert.equal(h.latest().running, true);

    assert.notEqual(
        h.latest().progress?.status,
        "cancelled"
    );

    h.monitor.finish("job-one", {
        status: "cancelled"
    });

    assert.equal(h.latest().progress.status, "cancelled");
    assert.equal(h.latest().running, false);
    assert.equal(h.timers.size, 0);
});

test("permits retry when cancellation is not accepted", async () => {
    let attempts = 0;

    const h = harness(async () => {
        attempts++;

        return attempts > 1;
    });

    h.monitor.start("job-one", "create");

    assert.equal(await h.monitor.cancel(), false);
    assert.equal(h.latest().cancelPending, false);
    assert.equal(h.latest().cancelAccepted, false);

    assert.match(h.latest().notice, /not accepted/);

    assert.equal(await h.monitor.cancel(), true);

    assert.equal(attempts, 2);
});

test("ignores stale polling responses from previous jobs", async () => {
    let resolve;

    const h = harness(() => new Promise(done => {
        resolve = done;
    }));

    h.monitor.start("old-job", "create");

    const pending = h.tick();

    h.monitor.finish("old-job", {
        status: "completed"
    });

    h.monitor.start("new-job", "extract");

    resolve({
        status: "running",
        percentage: 80
    });

    await pending;

    assert.equal(h.latest().id, "new-job");
    assert.equal(h.latest().progress, null);
    assert.equal(h.timers.size, 1);
});

test("late cancellation does not override successful completion", async () => {
    let resolve;

    const h = harness(() => new Promise(done => {
        resolve = done;
    }));

    h.monitor.start("job-one", "create");

    const cancellation = h.monitor.cancel();

    assert.equal(h.latest().cancelPending, true);

    h.monitor.finish("job-one", {
        status: "completed"
    });

    resolve(true);

    await cancellation;

    assert.equal(h.latest().progress.status, "completed");
    assert.equal(h.latest().running, false);
    assert.equal(h.timers.size, 0);
});

test("formats known and unknown operation durations", () => {
    assert.equal(api.formatDuration(null), "—");
    assert.equal(api.formatDuration(-1), "—");
    assert.equal(api.formatDuration(Infinity), "—");
    assert.equal(api.formatDuration(0), "0s");
    assert.equal(api.formatDuration(5.2), "6s");
    assert.equal(api.formatDuration(65), "1m 5s");
    assert.equal(api.formatDuration(3660), "1h 1m");
});
