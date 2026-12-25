(() => {
    "use strict";

    const MAX_FINISHED_JOBS = 100;

    function pruneFinished(queue, limit = MAX_FINISHED_JOBS) {
        const terminal = new Set([
            "completed",
            "cancelled",
            "incomplete",
            "failed"
        ]);

        let excess = queue.filter(
            job => terminal.has(job.state)
        ).length - limit;

        for (let index = 0;
            index < queue.length && excess > 0;) {
            const job = queue[index];

            if (!terminal.has(job.state)) {
                index++;
                continue;
            }

            job.element?.remove?.();
            queue.splice(index, 1);
            excess--;
        }
    }

    const labels = {
        create: "Create Archive",
        extract: "Extract Archive",
        inspect: "Inspect Archive",
        verify: "Verify Archive",
        hash: "Archive SHA-256",
        diff: "Archive Diff",
        xray: "Archive X-Ray",
        manifest_create: "Create Manifest",
        manifest_verify: "Verify Manifest",
        simulate: "Extraction Simulator",
        advise: "Compression Advisor"
    };

    const writingOperations = new Set([
        "create",
        "extract",
        "manifest_create"
    ]);

    function describe(request) {
        return [
            ...(request.sources || []),
            request.source,
            request.left,
            request.right,
            request.manifest,
            request.destination
                ? `Destination: ${request.destination}`
                : null
        ].filter(Boolean).join("\n");
    }

    function resultMessage(response) {
        if (response.progress?.status === "cancelled") {
            return "Operation cancelled.";
        }

        if (!response.ok) {
            return response.error || "Archive operation failed.";
        }

        const data = response.data || {};

        if (data.operation === "manifest_verify"
            && data.verified === false) {
            return "Completed — verification differences detected.";
        }

        if (data.operation === "diff") {
            return data.has_differences
                ? "Completed — archive differences detected."
                : data.deep
                    ? "Completed — compared contents match."
                    : "Completed — no known differences; content unverified.";
        }

        if (data.operation === "simulate"
            && data.can_attempt_extraction === false) {
            return "Completed — extraction is currently blocked.";
        }

        if (data.operation === "xray") {
            return `Completed — ${data.finding_groups ?? 0} finding groups.`;
        }

        return "Archive operation completed.";
    }

    function settle(job, response) {
        const resolve = job.resolve;

        job.resolve = null;

        if (resolve) resolve(response);

        if (["completed", "cancelled", "incomplete", "failed"]
            .includes(job.state)) {
            job.request = null;
        }
    }

    function update(job) {
        job.element.dataset.state = job.state;

        const running = job.state === "running";
        const queued = job.state === "queued";

        const progress = job.progress || {};
        const percentage =
            Number.isFinite(progress.percentage)
                ? Math.min(
                    progress.percentage,
                    job.state === "completed" ? 100 : 99.9
                )
                : null;

        job.bar.hidden = !running
            && job.state !== "completed";

        if (job.state === "completed") {
            job.bar.value = 100;
        } else if (Number.isFinite(percentage)) {
            job.bar.value = Math.max(
                0, Math.min(100, percentage)
            );
        } else {
            job.bar.removeAttribute("value");
        }

        job.cancelButton.hidden = !running && !queued;

        job.cancelButton.disabled =
            !!job.cancelRequested
            || !!progress.cancellation_requested;

        job.cancelButton.textContent =
            job.cancelButton.disabled
                ? "Cancelling..."
                : "Cancel";

        const lines = [job.message];

        if (running && job.progress) {
            const bytes = globalThis.FileWorksArchiveForms.bytes;

            if (Number.isFinite(percentage)) {
                lines.push(`${percentage.toFixed(1)}% processed`);
            }

            lines.push(
                `${bytes(progress.processed_bytes ?? 0)} / ` +
                `${bytes(progress.total_bytes)}`
            );

            lines.push(
                `Entries: ${progress.processed_entries ?? 0} / ` +
                `${progress.total_entries ?? "—"}`
            );

            if (progress.bytes_per_second > 0) {
                lines.push(
                    `${bytes(progress.bytes_per_second)}/s`
                );
            }

            if (Number.isFinite(progress.remaining_seconds)) {
                lines.push(
                    `Remaining: ${Math.ceil(progress.remaining_seconds)}s`
                );
            }
        }

        if (running && job.cancelRequested) {
            lines.push("Cancellation requested");
        }

        job.detail.textContent = lines.filter(Boolean).join("\n");
    }

    function enqueue(id, request) {
        if (!explorerInvoke) {
            return Promise.reject(
                new Error("Desktop backend is unavailable.")
            );
        }

        if (window.fileworksTrashRunning
            || window.fileworksRecoveryRunning) {
            return Promise.reject(new Error(
                "Finish the current recovery or recycle operation first."
            ));
        }

        if (typeof request?.operation !== "string"
            || !Object.hasOwn(labels, request.operation)) {
            return Promise.reject(
                new Error("Unknown archive operation.")
            );
        }

        if (operationQueue.some(job => job.id === id)) {
            return Promise.reject(
                new Error("Duplicate archive job ID.")
            );
        }

        return new Promise((resolve, reject) => {
            const job = {
                id,
                archive: true,
                action: request.operation,
                request,
                label: labels[request.operation],
                source: describe(request),
                destination: "",
                state: "queued",
                message: "Waiting for execution",
                progress: null,
                cancelRequested: false,
                resolve
            };

            try {
                createJobElement(job);
                updateJob(job);

                operationQueue.push(job);

                byId("queue-empty").hidden = true;
            } catch (error) {
                const index = operationQueue.indexOf(job);
                if (index >= 0) operationQueue.splice(index, 1);
                job.element?.remove?.();
                reject(error);
                return;
            }

            runQueue().catch(error => {
                if (job.state !== "queued") return;

                job.state = "incomplete";
                job.message = String(error);

                settle(job, {
                    job_id: job.id,
                    ok: false,
                    error: job.message,
                    progress: { status: "failed" }
                });

                updateJob(job);
            });
        });
    }

    async function execute(job) {
        if (job.state !== "queued") {
            return;
        }

        job.state = "running";
        job.message = "Preparing archive operation...";

        let timer;
        let response;

        try {
            updateJob(job);
            let polling = false;

            timer = setInterval(async () => {
                if (polling || job.state !== "running") return;

                polling = true;

                try {
                    const progress = await explorerInvoke(
                        "archive_studio_progress",
                        { jobId: job.id }
                    );

                    if (progress && job.state === "running") {
                        job.progress = progress;
                        job.message = "Processing archive...";
                        updateJob(job);
                    }
                } catch {
                    // The final backend response remains authoritative.
                } finally {
                    polling = false;
                }
            }, 250);

            response = await explorerInvoke(
                "archive_studio_run",
                {
                    jobId: job.id,
                    request: job.request
                }
            );

            if (!response || response.job_id !== job.id
                || typeof response.ok !== "boolean"
                || (response.ok && ["failed", "cancelled"].includes(response.progress?.status))) {
                throw new Error("Invalid archive backend response.");
            }

            job.progress = response.progress || null;

            job.state = response.ok
                ? "completed"
                : job.progress?.status === "cancelled"
                    ? "cancelled"
                    : "incomplete";

            job.message = resultMessage(response);

            if (response.history_id) {
                job.message += `\nOperation ID: ${response.history_id}`;
            }

            if (response.history_warning) {
                job.message += `\nHistory warning: ${response.history_warning}`;
            }
        } catch (error) {
            job.state = "incomplete";
            job.message = String(error?.message || error);

            response = {
                job_id: job.id,
                ok: false,
                error: job.message,
                progress: { status: "failed" }
            };

            job.progress = response.progress;
        } finally {
            if (timer !== undefined) clearInterval(timer);

            // Resolve the form even if updating the queue view fails.
            settle(job, response);

            try {
                updateJob(job);
            } catch {
                // A detached view must not block the next queued operation.
            }

            if (typeof loadHistory === "function"
                && typeof activePage !== "undefined"
                && activePage === "history") {
                try {
                    await loadHistory();
                } catch {
                    // History can be refreshed manually.
                }
            }

            if (writingOperations.has(job.action)) {
                try {
                    await refreshExplorerPanels();
                } catch {
                    // Refresh failure must not change operation outcome.
                }
            }
        }
    }

    async function cancel(job) {
        if (job.state === "queued") {
            job.state = "cancelled";
            job.message = "Cancelled before execution";

            job.progress = { status: "cancelled" };

            settle(job, {
                job_id: job.id,
                ok: false,
                error: job.message,
                progress: job.progress
            });

            updateJob(job);
            pruneFinished(operationQueue);

            return true;
        }

        if (job.state !== "running"
            || job.cancelRequested) {
            return false;
        }

        job.cancelRequested = true;
        updateJob(job);

        try {
            const accepted = await explorerInvoke(
                "archive_studio_cancel",
                { jobId: job.id }
            );

            if (job.state !== "running") return false;

            if (!accepted) {
                job.cancelRequested = false;
                job.message = "Cancellation unavailable. Retry if needed.";
            }

            return accepted === true;
        } catch (error) {
            if (job.state === "running") {
                job.cancelRequested = false;
                job.message = String(error?.message || error);
            }

            return false;
        } finally {
            updateJob(job);
        }
    }

    async function monitorCall(command, args) {
        const job = operationQueue.find(
            item => item.archive && item.id === args.jobId
        );

        if (!job) return null;

        if (command === "archive_studio_progress") {
            if (job.state === "queued") {
                return { status: "queued" };
            }

            return {
                ...(job.progress || {
                    status: job.state === "running"
                        ? "pending"
                        : job.state
                }),
                cancellation_requested:
                    !!job.cancelRequested
                    || !!job.progress?.cancellation_requested
            };
        }

        if (command === "archive_studio_cancel") {
            return cancel(job);
        }

        throw new Error("Unknown archive queue command.");
    }

    globalThis.FileWorksArchiveQueue = Object.freeze({
        enqueue,
        execute,
        cancel,
        update,
        monitorCall,
        describe,
        resultMessage,
        pruneFinished
    });
})();
