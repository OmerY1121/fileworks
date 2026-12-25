"use strict";

async function installArchiveMock(page, options = {}) {
    await page.addInitScript(config => {
        const mock = {
            calls: [],
            nativeCalls: [],
            pickerCalls: [],
            selections: [...(config.selections || [])],
            responses: config.responses || {},
            deferred: config.deferred || [],
            pending: new Map()
        };

        window.__fwArchiveMock = mock;

        function finalResponse(jobId, response) {
            return {
                job_id: jobId,
                progress: { status: "completed" },
                ok: true,
                ...response
            };
        }

        window.__TAURI__ = {
            core: {
                async invoke(command, args = {}) {
                    const jobId = args.jobId;

                    if (command === "archive_studio_run") {
                        mock.calls.push({
                            command,
                            args
                        });

                        const operation = args.request.operation;

                        if (mock.deferred.includes(operation)) {
                            return new Promise(resolve => {
                                mock.pending.set(jobId, resolve);
                            });
                        }

                        const response = mock.responses[operation];

                        if (!response) {
                            throw new Error(
                                `Missing test response: ${operation}`
                            );
                        }

                        return finalResponse(jobId, response);
                    }

                    if (command === "archive_studio_progress") {
                        if (!mock.pending.has(jobId)) return null;

                        return {
                            status: "running",
                            processed_bytes: 512,
                            total_bytes: 1024,
                            processed_entries: 1,
                            total_entries: 2,
                            percentage: 50,
                            bytes_per_second: 256,
                            remaining_seconds: 2,
                            elapsed_seconds: 2
                        };
                    }

                    if (command === "archive_studio_cancel") {
                        mock.calls.push({ command, args });

                        const finish = mock.pending.get(jobId);

                        if (!finish) return false;

                        mock.pending.delete(jobId);

                        finish({
                            job_id: jobId,
                            ok: false,
                            error: "Operation cancelled.",
                            progress: { status: "cancelled" }
                        });

                        return true;
                    }

                    // No native filesystem operations in browser tests.
                    mock.nativeCalls.push({ command, args });

                    throw new Error(
                        `Native command unavailable in GUI test: ${command}`
                    );
                }
            },

            dialog: {
                async open(options) {
                    mock.pickerCalls.push({
                        command: "open",
                        options
                    });

                    return mock.selections.shift() ?? null;
                },

                async save(options) {
                    mock.pickerCalls.push({
                        command: "save",
                        options
                    });

                    return mock.selections.shift() ?? null;
                }
            }
        };
    }, options);
}

async function requests(page) {
    return page.evaluate(() =>
        window.__fwArchiveMock.calls
            .filter(call => call.command === "archive_studio_run")
            .map(call => call.args.request)
    );
}

async function openPanel(view, title) {
    const operation = view.locator(".fw-archive-nav-button").filter({ hasText: title });
    if (!await operation.isVisible()) {
        await view.locator(".fw-archive-advanced summary").click();
    }
    await operation.click();

    return view.locator(".fw-archive-panel-body");
}

module.exports = {
    installArchiveMock,
    requests,
    openPanel
};
