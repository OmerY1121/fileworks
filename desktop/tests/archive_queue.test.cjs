"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const root = path.join(__dirname, "../ui");

const source = fs.readFileSync(
    path.join(root, "archive_queue.js"),
    "utf8"
);

function setup(invoke) {
    const queue = [];
    const timers = new Map();
    const empty = { hidden: false };

    let refreshes = 0;
    let nextTimer = 0;
    let queueStarts = 0;

    const context = vm.createContext({
        operationQueue: queue,

        window: {
            fileonautTrashRunning: false,
            fileonautRecoveryRunning: false
        },

        explorerInvoke: invoke || (async (_, args) => ({
            job_id: args.jobId,
            ok: true,
            data: { operation: args.request?.operation },
            progress: { status: "completed" }
        })),

        byId: () => empty,

        FileonautArchiveForms: {
            bytes: value => `${value ?? "—"} B`
        },

        createJobElement(job) {
            job.element = { dataset: {} };
            job.detail = { textContent: "" };
            job.cancelButton = {};

            job.bar = {
                removeAttribute(name) {
                    delete this[name];
                }
            };
        },

        updateJob(job) {
            context.FileonautArchiveQueue.update(job);
        },

        async runQueue() {
            queueStarts++;
        },

        async refreshExplorerPanels() {
            refreshes++;
        },

        setInterval(callback, delay) {
            assert.equal(delay, 250);

            const id = ++nextTimer;
            timers.set(id, callback);

            return id;
        },

        clearInterval(id) {
            timers.delete(id);
        }
    });

    vm.runInContext(source, context);

    return {
        api: context.FileonautArchiveQueue,
        context,
        queue,
        timers,
        empty,
        refreshes: () => refreshes,
        queueStarts: () => queueStarts
    };
}

const inspect = {
    operation: "inspect",
    source: "backup.zip"
};

test("adds archive operations to the shared queue", async () => {
    const h = setup();

    const pending = h.api.enqueue("job-1", inspect);

    assert.equal(h.queue.length, 1);
    assert.equal(h.queue[0].state, "queued");
    assert.equal(h.queue[0].archive, true);
    assert.equal(h.queue[0].label, "Inspect Archive");
    assert.equal(h.empty.hidden, true);
    assert.equal(h.queueStarts(), 1);

    await h.api.execute(h.queue[0]);

    const result = await pending;

    assert.equal(result.ok, true);
    assert.equal(h.queue[0].state, "completed");
});

test("preserves existing queue order", async () => {
    const h = setup();

    h.queue.push({
        id: "copy-1",
        action: "copy",
        state: "queued"
    });

    const pending = h.api.enqueue("archive-1", inspect);

    assert.equal(h.queue[0].id, "copy-1");
    assert.equal(h.queue[1].id, "archive-1");

    await h.api.cancel(h.queue[1]);
    await pending;
});

test("cancels queued jobs without executing the backend", async () => {
    let calls = 0;

    const h = setup(async () => {
        calls++;
    });

    const pending = h.api.enqueue("job-1", inspect);
    const job = h.queue[0];

    assert.equal(await h.api.cancel(job), true);

    const result = await pending;

    assert.equal(result.ok, false);
    assert.equal(result.progress.status, "cancelled");
    assert.equal(job.state, "cancelled");
    assert.equal(calls, 0);
});

test("exposes queued status to the Studio monitor", async () => {
    const h = setup();

    const pending = h.api.enqueue("job-1", inspect);

    const progress = await h.api.monitorCall(
        "archive_studio_progress",
        { jobId: "job-1" }
    );

    assert.equal(progress.status, "queued");

    await h.api.cancel(h.queue[0]);
    await pending;
});

test("shares cached progress without duplicate backend polling", async () => {
    const h = setup(async () => {
        throw new Error("Unexpected backend call");
    });

    const pending = h.api.enqueue("job-1", inspect);

    const job = h.queue[0];

    job.progress = {
        status: "running",
        percentage: 42,
        processed_bytes: 420
    };

    job.state = "running";

    const progress = await h.api.monitorCall(
        "archive_studio_progress",
        { jobId: "job-1" }
    );

    assert.equal(progress.percentage, 42);
    assert.equal(progress.processed_bytes, 420);

    job.state = "queued";

    await h.api.cancel(job);
    await pending;
});

test("waits for backend confirmation of running cancellation", async () => {
    let finish;

    const h = setup(async (command, args) => {
        if (command === "archive_studio_cancel") {
            return true;
        }

        return new Promise(resolve => {
            finish = () => resolve({
                job_id: args.jobId,
                ok: false,
                error: "Cancelled",
                progress: { status: "cancelled" }
            });
        });
    });

    const pending = h.api.enqueue("job-1", inspect);
    const job = h.queue[0];

    const execution = h.api.execute(job);

    assert.equal(job.state, "running");

    assert.equal(
        await h.api.cancel(job),
        true
    );

    assert.equal(job.state, "running");
    assert.equal(job.cancelRequested, true);

    finish();

    await execution;

    const response = await pending;

    assert.equal(response.progress.status, "cancelled");
    assert.equal(job.state, "cancelled");
    assert.equal(h.timers.size, 0);
});

test("blocks archive jobs during recovery and recycle operations", async () => {
    const h = setup();

    for (const flag of [
        "fileonautTrashRunning",
        "fileonautRecoveryRunning"
    ]) {
        h.context.window[flag] = true;

        await assert.rejects(
            h.api.enqueue("job-1", inspect),
            /Finish the current/
        );

        h.context.window[flag] = false;
    }

    assert.equal(h.queue.length, 0);
});

test("rejects duplicate archive job identifiers", async () => {
    const h = setup();

    const pending = h.api.enqueue("job-1", inspect);

    await assert.rejects(
        h.api.enqueue("job-1", inspect),
        /Duplicate/
    );

    await h.api.cancel(h.queue[0]);
    await pending;
});

test("refreshes Explorer only after writing operations", async () => {
    const h = setup();

    const readOnly = h.api.enqueue("read-1", inspect);

    await h.api.execute(h.queue[0]);
    await readOnly;

    assert.equal(h.refreshes(), 0);

    const writing = h.api.enqueue("write-1", {
        operation: "create",
        sources: ["data.txt"],
        destination: "backup.zip"
    });

    await h.api.execute(h.queue[1]);
    await writing;

    assert.equal(h.refreshes(), 1);
});

test("preserves backend failures and releases polling timers", async () => {
    const h = setup(async () => {
        throw new Error("Invalid archive");
    });

    const pending = h.api.enqueue("job-1", inspect);

    await h.api.execute(h.queue[0]);

    const response = await pending;

    assert.equal(response.ok, false);
    assert.equal(response.error, "Invalid archive");
    assert.equal(h.queue[0].state, "incomplete");
    assert.equal(h.timers.size, 0);
});

test("distinguishes operation completion from verification success", () => {
    const h = setup();

    const message = h.api.resultMessage({
        ok: true,
        data: {
            operation: "manifest_verify",
            verified: false
        }
    });

    assert.match(message, /differences detected/);

    const quick = h.api.resultMessage({
        ok: true,
        data: {
            operation: "diff",
            deep: false,
            has_differences: false
        }
    });

    assert.match(quick, /content unverified/);
});

test("registers archive jobs in the existing operation dispatcher", () => {
    const ops = fs.readFileSync(
        path.join(root, "file_ops.js"),
        "utf8"
    );

    const html = fs.readFileSync(
        path.join(root, "index.html"),
        "utf8"
    );

    const forms = fs.readFileSync(
        path.join(root, "archive_forms.js"),
        "utf8"
    );

    for (const method of ["execute", "update", "cancel"]) {
        assert.ok(
            ops.includes(
                `FileonautArchiveQueue.${method}(job)`
            )
        );
    }

    assert.ok(forms.includes("queue.enqueue(jobId, request)"));

    assert.ok(
        html.indexOf('src="archive_queue.js"')
        > html.indexOf('src="file_ops.js"')
    );
});

test("displays journal identifiers in completed archive jobs", async () => {
    const h = setup(async (_, args) => ({
        job_id: args.jobId,
        ok: true,
        data: { operation: "inspect" },
        progress: { status: "completed" },
        history_id: "op-test-record"
    }));

    const pending = h.api.enqueue("job-1", inspect);

    await h.api.execute(h.queue[0]);
    await pending;

    assert.equal(h.queue[0].state, "completed");

    assert.match(
        h.queue[0].message,
        /Operation ID: op-test-record/
    );
});

test("preserves successful operation with journal warning", async () => {
    const h = setup(async (_, args) => ({
        job_id: args.jobId,
        ok: true,
        data: { operation: "create" },
        progress: { status: "completed" },
        history_warning: "Unable to finalize history record"
    }));

    const pending = h.api.enqueue("job-1", {
        operation: "create",
        sources: ["source.txt"],
        destination: "archive.zip"
    });

    await h.api.execute(h.queue[0]);

    const response = await pending;

    assert.equal(response.ok, true);
    assert.equal(h.queue[0].state, "completed");

    assert.match(
        h.queue[0].message,
        /History warning/
    );
});

function setupStudioQueue(invoke) {
    const h = setup(invoke);

    let nextJob = 0;

    h.context.FileonautArchiveStudio = {
        registerPanel() {}
    };

    h.context.crypto = {
        randomUUID: () => `integration-job-${++nextJob}`
    };

    vm.runInContext(
        fs.readFileSync(
            path.join(root, "archive_forms.js"),
            "utf8"
        ),
        h.context
    );

    return {
        ...h,
        forms: h.context.FileonautArchiveForms
    };
}

test("connects Archive Studio requests to the shared queue", async () => {
    const h = setupStudioQueue(async (command, args) => {
        assert.equal(command, "archive_studio_run");

        return {
            job_id: args.jobId,
            ok: true,
            data: {
                operation: "inspect",
                files: 3
            },
            progress: { status: "completed" },
            history_id: "op-integration-test"
        };
    });

    const pending = h.forms.execute(inspect);

    assert.equal(h.queue.length, 1);
    assert.equal(h.forms.activeJob(), h.queue[0].id);

    await h.api.execute(h.queue[0]);

    const result = await pending;

    assert.equal(result.files, 3);

    assert.equal(
        result.history_id,
        "op-integration-test"
    );

    assert.equal(h.queue[0].state, "completed");
    assert.equal(h.forms.activeJob(), null);
});

test("releases Archive Studio after queued cancellation", async () => {
    let calls = 0;

    const h = setupStudioQueue(async () => {
        calls++;
    });

    const pending = h.forms.execute(inspect);

    const rejection = assert.rejects(
        pending, /cancelled/i
    );

    const job = h.queue[0];

    assert.equal(
        await h.api.monitorCall(
            "archive_studio_cancel",
            { jobId: job.id }
        ),
        true
    );

    await rejection;

    assert.equal(h.forms.activeJob(), null);
    assert.equal(job.state, "cancelled");
    assert.equal(calls, 0);

    await h.api.execute(job);

    assert.equal(calls, 0);
});

test("connects running cancellation across Studio and Queue", async () => {
    let finish;

    const h = setupStudioQueue(async (command, args) => {
        if (command === "archive_studio_cancel") {
            return true;
        }

        return new Promise(resolve => {
            finish = () => resolve({
                job_id: args.jobId,
                ok: false,
                error: "Cancelled",
                progress: { status: "cancelled" },
                history_id: "op-cancelled-test"
            });
        });
    });

    const pending = h.forms.execute(inspect);

    const rejection = assert.rejects(
        pending, /cancelled/i
    );

    const job = h.queue[0];

    const execution = h.api.execute(job);

    assert.equal(job.state, "running");

    await h.api.monitorCall(
        "archive_studio_cancel",
        { jobId: job.id }
    );

    assert.equal(job.cancelRequested, true);
    assert.equal(job.state, "running");
    assert.notEqual(h.forms.activeJob(), null);

    finish();

    await execution;
    await rejection;

    assert.equal(job.state, "cancelled");
    assert.equal(h.forms.activeJob(), null);
    assert.equal(h.timers.size, 0);
});

test("does not execute completed archive jobs again", async () => {
    let calls = 0;

    const h = setup(async (_, args) => {
        calls++;

        return {
            job_id: args.jobId,
            ok: true,
            data: { operation: "inspect" },
            progress: { status: "completed" }
        };
    });

    const pending = h.api.enqueue("job-1", inspect);

    const job = h.queue[0];

    await h.api.execute(job);
    await pending;

    assert.equal(job.state, "completed");
    assert.equal(calls, 1);

    await h.api.execute(job);

    assert.equal(calls, 1);
    assert.equal(job.state, "completed");
    assert.equal(h.timers.size, 0);
});

test("allows retry after backend rejects cancellation", async () => {
    let finish;
    let attempts = 0;

    const h = setup(async (command, args) => {
        if (command === "archive_studio_cancel") {
            attempts++;
            return attempts === 2;
        }

        return new Promise(resolve => {
            finish = () => resolve({
                job_id: args.jobId,
                ok: false,
                error: "Cancelled",
                progress: { status: "cancelled" }
            });
        });
    });

    const pending = h.api.enqueue("job-1", inspect);
    const job = h.queue[0];

    const execution = h.api.execute(job);

    assert.equal(await h.api.cancel(job), false);

    assert.equal(job.cancelRequested, false);
    assert.equal(job.cancelButton.disabled, false);

    assert.equal(await h.api.cancel(job), true);
    assert.equal(job.cancelRequested, true);

    finish();

    await execution;
    await pending;

    assert.equal(attempts, 2);
    assert.equal(job.state, "cancelled");
});

test("rejects inherited and invalid archive operation names", async () => {
    const h = setup();

    for (const operation of [
        "constructor",
        "toString",
        "__proto__",
        "hasOwnProperty",
        "delete",
        "",
        null,
        42
    ]) {
        await assert.rejects(
            h.api.enqueue("security-test", {
                operation,
                source: "archive.zip"
            }),
            /Unknown archive operation/
        );
    }

    assert.equal(h.queue.length, 0);
    assert.equal(h.queueStarts(), 0);
    assert.equal(h.timers.size, 0);
});

test("limits retained terminal queue entries", () => {
    const h = setup();

    const removed = [];

    const jobs = Array.from(
        { length: 120 },
        (_, index) => ({
            id: `job-${index}`,
            state: "completed",
            element: {
                remove() {
                    removed.push(index);
                }
            }
        })
    );

    h.api.pruneFinished(jobs);

    assert.equal(jobs.length, 100);
    assert.equal(removed.length, 20);
    assert.equal(jobs[0].id, "job-20");
    assert.equal(jobs.at(-1).id, "job-119");
});

test("never prunes queued or running operations", () => {
    const h = setup();

    const queued = { id: "queued", state: "queued" };
    const running = { id: "running", state: "running" };

    const jobs = [
        queued,
        { state: "completed" },
        running,
        { state: "cancelled" },
        { state: "incomplete" },
        { state: "completed" }
    ];

    h.api.pruneFinished(jobs, 2);

    assert.equal(jobs.length, 4);
    assert.ok(jobs.includes(queued));
    assert.ok(jobs.includes(running));

    assert.equal(
        jobs.filter(job =>
            !["queued", "running"].includes(job.state)
        ).length,
        2
    );
});

test("failed rendering leaves no executable job behind", async () => {
    const h = setup();
    h.context.byId = () => null;
    await assert.rejects(h.api.enqueue("rollback", inspect));
    assert.equal(h.queue.length, 0);
    assert.equal(h.queueStarts(), 0);
});

test("view failure settles a job and leaves the next one usable", async () => {
    const h = setup();
    const first = h.api.enqueue("first", inspect);
    const second = h.api.enqueue("second", inspect);
    const update = h.context.updateJob;
    h.context.updateJob = () => { throw new Error("detached view"); };
    await h.api.execute(h.queue[0]);
    assert.equal((await first).ok, false);
    assert.equal(h.queue[0].state, "incomplete");
    h.context.updateJob = update;
    await h.api.execute(h.queue[1]);
    assert.equal((await second).ok, true);
    assert.equal(h.timers.size, 0);
});

test("timer setup failure releases the archive form", async () => {
    const h = setup();
    h.context.setInterval = () => { throw new Error("no timer"); };
    const pending = h.api.enqueue("timer", inspect);
    await h.api.execute(h.queue[0]);
    assert.equal((await pending).ok, false);
    assert.equal(h.queue[0].request, null);
});

test("a late rendering error preserves the backend result", async () => {
    const h = setup();
    const pending = h.api.enqueue("late", inspect);
    h.context.updateJob = job => {
        if (job.state === "completed") throw new Error("detached view");
    };
    await h.api.execute(h.queue[0]);
    assert.equal((await pending).ok, true);
    assert.equal(h.timers.size, 0);
});

test("contradictory and non-boolean successes are rejected", async () => {
    for (const reply of [{ ok: "false" }, { ok: true, progress: { status: "cancelled" } }]) {
        const h = setup(async () => ({ job_id: "invalid", ...reply }));
        const pending = h.api.enqueue("invalid", inspect);
        await h.api.execute(h.queue[0]);
        assert.equal((await pending).ok, false);
        assert.equal(h.queue[0].state, "incomplete");
        assert.equal(h.timers.size, 0);
    }
});
