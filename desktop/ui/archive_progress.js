var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";

    const POLL_INTERVAL = 250;

    function createMonitor({
        call,
        publish,
        schedule = (fn, delay) => setTimeout(fn, delay),
        unschedule = handle => clearTimeout(handle)
    }) {
        let current = null;

        function emit(job) {
            if (current !== job) return;

            publish({
                id: job.id,
                operation: job.operation,
                running: job.running,
                progress: job.progress,
                cancelPending: job.cancelPending,
                cancelAccepted: job.cancelAccepted,
                notice: job.notice
            });
        }

        function enqueue(job) {
            if (current !== job || !job.running) return;

            job.timer = schedule(
                () => poll(job),
                POLL_INTERVAL
            );
        }

        async function poll(job) {
            job.timer = null;

            if (current !== job || !job.running) return;

            try {
                const progress = await call(
                    "archive_studio_progress",
                    { jobId: job.id }
                );

                if (current !== job || !job.running) return;

                if (progress && typeof progress === "object") {
                    job.progress = progress;
                }
            } catch {
                // A polling failure must not terminate the operation.
            }

            if (current === job && job.running) {
                emit(job);
                enqueue(job);
            }
        }

        function start(id, operation) {
            if (current?.running) {
                throw new Error(fwText("An archive operation is already monitored."));
            }

            const job = {
                id,
                operation,
                running: true,
                timer: null,
                progress: null,
                cancelPending: false,
                cancelAccepted: false,
                notice: ""
            };

            current = job;

            emit(job);
            enqueue(job);
        }

        function finish(id, progress, error = null) {
            const job = current;

            if (!job || job.id !== id) return;

            job.running = false;

            if (job.timer !== null) {
                unschedule(job.timer);
                job.timer = null;
            }

            job.progress = progress || {
                status: error ? "failed" : "completed"
            };

            job.cancelPending = false;
            job.notice = error ? fwText(String(error.message || error)) : "";

            emit(job);
        }

        async function cancel() {
            const job = current;

            if (!job?.running
                || job.cancelPending
                || job.cancelAccepted) {
                return false;
            }

            job.cancelPending = true;
            job.notice = "";

            emit(job);

            try {
                const accepted = await call(
                    "archive_studio_cancel",
                    { jobId: job.id }
                );

                if (current !== job || !job.running) return false;

                job.cancelAccepted = accepted === true;

                if (!job.cancelAccepted) {
                    job.notice =
                        fwText("Cancellation was not accepted. You may retry.");
                }

                return job.cancelAccepted;
            } catch (error) {
                if (current === job && job.running) {
                    job.notice = fwText(String(error.message || error));
                }

                return false;
            } finally {
                if (current === job && job.running) {
                    job.cancelPending = false;
                    emit(job);
                }
            }
        }

        return Object.freeze({
            start,
            finish,
            cancel
        });
    }

    function formatDuration(seconds) {
        if (!Number.isFinite(seconds) || seconds < 0) {
            return "—";
        }

        const total = Math.ceil(seconds);
        const hours = Math.floor(total / 3600);
        const minutes = Math.floor(total % 3600 / 60);
        const remaining = total % 60;

        if (hours) return `${hours}h ${minutes}m`;
        if (minutes) return `${minutes}m ${remaining}s`;

        return `${remaining}s`;
    }

    function mount(root, ui) {
        const panel = ui.element(
            "section", "fw-archive-progress"
        );

        panel.hidden = true;

        const title = ui.element("h3", "", fwText("Archive operation"));

        const status = ui.element(
            "p", "fw-archive-progress-status"
        );

        status.setAttribute("role", "status");
        status.setAttribute("aria-live", "polite");

        const bar = ui.element(
            "progress", "fw-archive-progress-bar"
        );

        bar.max = 100;
        bar.setAttribute("aria-label", fwText("Archive operation progress"));

        const details = ui.element(
            "div", "fw-archive-progress-details"
        );

        const notice = ui.element(
            "p", "fw-archive-muted"
        );

        const cancel = ui.button(
            fwText("Cancel operation"),
            () => monitor.cancel()
        );

        cancel.className += " fw-archive-cancel";

        panel.append(
            title,
            status,
            bar,
            details,
            notice,
            cancel
        );

        const labels = {
            create: fwText("Creating archive"),
            extract: fwText("Extracting archive"),
            inspect: fwText("Inspecting archive"),
            verify: fwText("Verifying archive"),
            hash: fwText("Calculating SHA-256"),
            diff: fwText("Comparing archives"),
            xray: fwText("Analyzing archive risks"),
            manifest_create: fwText("Creating manifest"),
            manifest_verify: fwText("Verifying manifest"),
            simulate: fwText("Simulating extraction"),
            advise: fwText("Analyzing compression")
        };

        function render(job) {
            const progress = job.progress || {};
            const state = progress.status || "pending";

            panel.hidden = false;

            title.textContent =
                labels[job.operation] || fwText("Archive operation");

            let statusText;

            if (state === "completed") {
                statusText = fwText("Completed");
            } else if (state === "cancelled") {
                statusText = fwText("Cancelled");
            } else if (state === "failed") {
                statusText = fwText("Failed");
            } else if (
                job.cancelAccepted
                || progress.cancellation_requested
            ) {
                statusText = fwText("Cancellation requested...");
            } else if (job.cancelPending) {
                statusText = fwText("Sending cancellation request...");
            } else {
                statusText = state === "running"
                    && progress.total_bytes > 0
                    && progress.processed_bytes >= progress.total_bytes
                    ? fwText("Finalizing...")
                    : state === "queued"
                    ? fwText("Waiting in operation queue...")
                    : state === "pending"
                        ? fwText("Preparing...")
                        : fwText("Running...");
            }

            if (status.textContent !== statusText) {
                status.textContent = statusText;
            }

            const displayedPercentage =
                Number.isFinite(progress.percentage)
                    ? Math.min(
                        progress.percentage,
                        state === "completed" ? 100 : 99.9
                    )
                    : null;

            if (state === "completed") {
                bar.value = 100;
            } else if (displayedPercentage !== null) {
                bar.value = Math.max(0, displayedPercentage);
            } else {
                bar.removeAttribute("value");
            }

            bar.hidden = !job.running && state !== "completed";

            const percentage = state === "completed"
                ? "100.0%"
                : displayedPercentage !== null
                    ? `${displayedPercentage.toFixed(1)}%`
                    : "—";

            const processed = ui.bytes(
                progress.processed_bytes ?? 0
            );

            const total = ui.bytes(progress.total_bytes);

            const entries = progress.processed_entries ?? 0;
            const totalEntries = progress.total_entries ?? "—";

            const speed = Number.isFinite(progress.bytes_per_second)
                ? `${ui.bytes(progress.bytes_per_second)}/s`
                : "—";

            details.replaceChildren();

            ui.summary(details, [
                [fwText("Progress"), percentage],
                [fwText("Processed"), `${processed} / ${total}`],
                [fwText("Entries"), `${entries} / ${totalEntries}`],
                [fwText("Speed"), speed],
                [fwText("Elapsed"), formatDuration(progress.elapsed_seconds)],
                [
                    fwText("Estimated remaining"),
                    job.running
                        ? formatDuration(progress.remaining_seconds)
                        : "—"
                ]
            ]);

            notice.textContent = job.notice || "";

            cancel.disabled = !job.running
                || job.cancelPending
                || job.cancelAccepted
                || progress.cancellation_requested === true;

            cancel.hidden = !job.running;
        }

        const monitor = createMonitor({
            call: (command, args) => {
                const queue = globalThis.FileWorksArchiveQueue;

                return queue
                    ? queue.monitorCall(command, args)
                    : ui.backend(command, args);
            },
            publish: render
        });

        const header = root.querySelector(".fw-archive-header");

        if (header) {
            header.after(panel);
        } else {
            root.prepend(panel);
        }

        return monitor;
    }

    globalThis.FileWorksArchiveProgress = Object.freeze({
        createMonitor,
        formatDuration,
        mount
    });
})();
