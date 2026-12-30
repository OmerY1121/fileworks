"use strict";

const {
    test,
    expect,
    openArchiveStudio
} = require("../fixtures.cjs");

const {
    installArchiveMock,
    requests,
    openPanel
} = require("../archive-mock.cjs");

const source = "C:\\Documents\\data.txt";
const archive = "D:\\Backups\\archive.zip";
const destination = "D:\\Backups\\Extracted";

function archiveReport(entries = []) {
    return {
        format: "zip",
        archive_bytes: 512,
        original_bytes: 1024,
        files: entries.length,
        directories: 0,
        integrity: "NotChecked",
        entries
    };
}

function entry(name) {
    return {
        name,
        directory: false,
        original_bytes: 128,
        compressed_bytes: 64,
        crc32: 12345
    };
}

async function setup(page, title, options) {
    await installArchiveMock(page, options);

    const view = await openArchiveStudio(page);
    const panel = await openPanel(view, title);

    return { view, panel };
}

async function submit(panel, title) {
    await panel.getByRole("button", {
        name: title,
        exact: true
    }).click();
}

test("creates archives using native picker selections", async ({ page }) => {
    const second = "C:\\Documents\\report.pdf";
    const folder = "C:\\Photos";

    const { panel } = await setup(page, "Create archive", {
        selections: [
            [source, second],
            folder,
            archive
        ],

        responses: {
            create: {
                data: {
                    operation: "create",
                    destination: archive,
                    format: "zip",
                    entries: 3,
                    original_bytes: 1024,
                    archive_bytes: 512
                }
            }
        }
    });

    await submit(panel, "Add files");
    await submit(panel, "Add folder");
    await submit(panel, "Beside first source");
    await expect(panel.getByLabel("Destination archive")).toHaveValue(source + ".zip");
    await panel.getByLabel("Archive format").selectOption("tar_gz");
    await expect(panel.getByLabel("Destination archive")).toHaveValue(source + ".tar.gz");
    await submit(panel, "Browse");

    await expect(
        panel.getByLabel("Source files and folders")
    ).toHaveValue([source, second, folder].join("\n"));

    await expect(
        panel.getByLabel("Destination archive")
    ).toHaveValue(archive);

    const format = panel.getByLabel("Archive format");
    const compression = panel.getByLabel("Compression level");

    await format.selectOption("tar");

    await expect(compression).toHaveValue("store");
    await expect(compression).toBeDisabled();

    await format.selectOption("zip");

    await expect(compression).toBeEnabled();
    await expect(compression).toHaveValue("balanced");

    await submit(panel, "Create archive");

    await expect(
        panel.locator(".fw-archive-message").last()
    ).toHaveText("Operation completed.");

    expect(await requests(page)).toEqual([{
        operation: "create",
        sources: [source, second, folder],
        destination: archive,
        format: "zip",
        compression: "balanced"
    }]);

    await expect(
        panel.locator(".fw-archive-result")
    ).toContainText("512 B");

    const calls = await page.evaluate(
        () => window.__fwArchiveMock.pickerCalls
    );

    expect(calls.map(call => call.command))
        .toEqual(["open", "open", "save"]);

    expect(calls[0].options.multiple).toBe(true);
    expect(calls[1].options.directory).toBe(true);
});

test("extracts into a new path selected from a parent folder", async ({ page }) => {
    const { panel } = await setup(page, "Extract files", {
        selections: [
            archive,
            "D:\\Backups"
        ],

        responses: {
            extract: {
                data: {
                    operation: "extract",
                    format: "zip",
                    destination
                }
            }
        }
    });

    await submit(panel, "Browse");
    await submit(panel, "Choose parent folder");

    const input = panel.getByLabel("New destination path");

    await expect(input).toHaveValue("D:\\Backups\\");

    await input.fill(destination);

    await submit(panel, "Extract files");

    await expect(
        panel.locator(".fw-archive-result")
    ).toContainText("Extraction completed");

    expect(await requests(page)).toEqual([{
        operation: "extract",
        source: archive,
        destination
    }]);
});

test("paginates archive inspector entries", async ({ page }) => {
    const entries = Array.from(
        { length: 205 },
        (_, index) => entry(`file-${index + 1}.txt`)
    );

    const { panel } = await setup(page, "Archive contents", {
        responses: {
            inspect: {
                data: {
                    operation: "inspect",
                    archive: archiveReport(entries)
                }
            }
        }
    });

    await panel.getByLabel("Source archive").fill(archive);

    await submit(panel, "Run Inspection");

    const result = panel.locator(".fw-archive-result");

    await expect(result.locator("tbody tr")).toHaveCount(100);

    await expect(result).toContainText("1–100 of 205");

    await submit(result, "Next");

    await expect(result).toContainText("101–200 of 205");

    await submit(result, "Next");

    await expect(result.locator("tbody tr")).toHaveCount(5);

    await expect(result).toContainText("201–205 of 205");

    await expect(
        result.getByRole("button", { name: "Next" })
    ).toBeDisabled();

    await submit(result, "Previous");

    await expect(result.locator("tbody tr")).toHaveCount(100);
});

test("supports checksum verification and SHA-256 inspection", async ({ page }) => {
    const hash = "ab".repeat(32);

    const { panel } = await setup(page, "Archive contents", {
        responses: {
            verify: {
                data: {
                    operation: "verify",
                    archive: {
                        ...archiveReport([entry("data.txt")]),
                        integrity: "ChecksumVerified"
                    }
                }
            },

            hash: {
                data: {
                    operation: "hash",
                    archive: archiveReport([entry("data.txt")]),
                    hashes: [{
                        name: "data.txt",
                        sha256: hash
                    }]
                }
            }
        }
    });

    await panel.getByLabel("Source archive").fill(archive);

    const mode = panel.getByLabel("Inspection mode");

    await mode.selectOption("verify");
    await submit(panel, "Run Inspection");

    await expect(
        panel.locator(".fw-archive-result")
    ).toContainText("ChecksumVerified");

    await mode.selectOption("hash");
    await submit(panel, "Run Inspection");

    await expect(
        panel.locator(".fw-archive-result")
    ).toContainText(hash);

    expect(await requests(page)).toEqual([
        { operation: "verify", source: archive },
        { operation: "hash", source: archive }
    ]);
});

test("renders X-Ray findings without claiming antivirus verification", async ({ page }) => {
    const { panel } = await setup(page, "Archive risks", {
        selections: [archive],
        responses: {
            xray: {
                data: {
                    operation: "xray",
                    archive: archiveReport([entry("script.exe")]),
                    finding_groups: 1,
                    format_mismatch: false,
                    heuristic_only: true,
                    antivirus_scan: false,
                    findings: [{
                        severity: "Warning",
                        kind: "Executable",
                        count: 1,
                        examples: ["script.exe"]
                    }]
                }
            }
        }
    });

    await panel.getByRole("button", { name: "Browse", exact: true }).click();
    await expect(panel.getByLabel("Source archive")).toHaveValue(archive);
    expect(await panel.getByLabel("Source archive").evaluate(input => input.previousElementSibling?.textContent)).toBe("Browse");

    await panel.getByLabel(
        "Verify archive checksums where supported"
    ).check();

    await submit(panel, "Check for risks");

    await expect(
        panel.locator(".fw-archive-finding")
    ).toContainText("script.exe");

    await expect(panel).toContainText("cannot detect all threats or replace a virus scan");

    expect(await requests(page)).toEqual([{
        operation: "xray",
        source: archive,
        verify: true
    }]);
});

test("compares archives and filters changed entries", async ({ page }) => {
    const right = "D:\\Backups\\other.zip";

    const { panel } = await setup(page, "Compare archives", {
        responses: {
            diff: {
                data: {
                    operation: "diff",
                    deep: true,
                    left_format: "zip",
                    right_format: "zip",
                    left_bytes: 128,
                    right_bytes: 128,
                    size_delta: 0,
                    added: 1,
                    removed: 0,
                    changed: 0,
                    metadata_matches: 0,
                    content_matches: 1,
                    unverified: 0,
                    has_differences: true,
                    entries: [
                        {
                            name: "same.txt",
                            kind: "ContentMatch",
                            left: { bytes: 128 },
                            right: { bytes: 128 }
                        },
                        {
                            name: "new.txt",
                            kind: "Added",
                            left: null,
                            right: { bytes: 128 }
                        }
                    ]
                }
            }
        }
    });

    await panel.getByLabel("Left archive").fill(archive);
    await panel.getByLabel("Right archive").fill(right);
    await panel.getByLabel("Comparison mode").selectOption("deep");

    await submit(panel, "Compare Archives");

    const result = panel.locator(".fw-archive-result");

    await expect(result).toContainText("Archive differences detected.");

    await expect(result.locator("tbody tr")).toHaveCount(1);
    await expect(result).toContainText("new.txt");
    await expect(result).not.toContainText("same.txt");

    await result.getByLabel("Show entries").selectOption("all");

    await expect(result.locator("tbody tr")).toHaveCount(2);
    await expect(result).toContainText("same.txt");

    expect(await requests(page)).toEqual([{
        operation: "diff",
        left: archive,
        right,
        deep: true
    }]);
});

test("creates and verifies manifests in independent forms", async ({ page }) => {
    const manifest = `${archive}.fwmanifest.json`;

    const { panel } = await setup(page, "Archive checksums", {
        responses: {
            manifest_create: {
                data: {
                    operation: "manifest_create",
                    destination: manifest,
                    algorithm: "SHA-256",
                    entries: 1,
                    manifest_bytes: 256
                }
            },

            manifest_verify: {
                data: {
                    operation: "manifest_verify",
                    verified: false,
                    format_changed: false,
                    expected_format: "zip",
                    actual_format: "zip",
                    expected_bytes: 128,
                    actual_bytes: 128,
                    counts: {
                        verified: 0,
                        modified: 1,
                        missing: 0,
                        unexpected: 0,
                        type_changed: 0,
                        size_changed: 0
                    },
                    entries: [{
                        path: "data.txt",
                        kind: "Modified",
                        expected_bytes: 128,
                        actual_bytes: 128
                    }]
                }
            }
        }
    });

    const create = panel.locator(".fw-archive-subsection").nth(0);
    const verify = panel.locator(".fw-archive-subsection").nth(1);

    await create.getByLabel("Source archive").fill(archive);

    await submit(create, "Create Manifest");

    await expect(
        create.locator(".fw-archive-result")
    ).toContainText(manifest);

    await verify.getByLabel("Source archive").fill(archive);

    await verify.getByLabel(
        "Verification manifest"
    ).fill(manifest);

    await submit(verify, "Verify Archive");

    await expect(
        verify.locator(".fw-archive-outcome")
    ).toHaveText("Verification differences detected.");

    await expect(
        verify.locator("tbody")
    ).toContainText("Modified");

    expect(await requests(page)).toEqual([
        {
            operation: "manifest_create",
            source: archive,
            destination: null
        },
        {
            operation: "manifest_verify",
            source: archive,
            manifest
        }
    ]);
});

test("reports blocked extraction simulations correctly", async ({ page }) => {
    const { panel } = await setup(page, "Extraction preview", {
        responses: {
            simulate: {
                data: {
                    operation: "simulate",
                    destination,
                    destination_status: "ExistingDirectory",
                    archive: archiveReport([entry("data.txt")]),
                    format_mismatch: false,
                    planned_files: 1,
                    planned_directories: 0,
                    can_attempt_extraction: false,
                    read_only: true,
                    space: {
                        required_bytes: 128,
                        available_bytes: 1024,
                        reserved_bytes: 256,
                        usable_bytes: 768,
                        missing_bytes: 0,
                        sufficient: true
                    }
                }
            }
        }
    });

    await panel.getByLabel("Source archive").fill(archive);

    await panel.getByLabel("New destination path").fill(destination);

    await submit(panel, "Simulate Extraction");

    await expect(
        panel.locator(".fw-archive-outcome")
    ).toHaveText("Extraction is currently blocked.");

    await expect(
        panel.locator(".fw-archive-result")
    ).toContainText("ExistingDirectory");

    await expect(panel).toContainText("No output was created.");

    expect(await requests(page)).toEqual([{
        operation: "simulate",
        source: archive,
        destination
    }]);
});

test("displays compression recommendations and estimates", async ({ page }) => {
    const { panel } = await setup(page, "Compression suggestions", {
        responses: {
            advise: {
                data: {
                    operation: "advise",
                    format: "gz",
                    compression: "maximum",
                    original_bytes: 1024,
                    estimated_payload_bytes: 256,
                    estimated_saved_bytes: 768,
                    estimated_savings_percent: 75,
                    sample_coverage_percent: 100,
                    files: 1,
                    directories: 0,
                    sampled_files: 1,
                    sampled_bytes: 1024,
                    represented_bytes: 1024,
                    expansion_policy_fallback: false
                }
            }
        }
    });

    await panel.getByLabel("Source files and folders").fill(source);

    await panel.getByLabel("Optimization goal")
        .selectOption("smallest_size");

    await submit(panel, "Analyze Compression");

    await expect(panel).toContainText("Estimated savings: 75.00%");

    await expect(
        panel.locator(".fw-archive-savings")
    ).toHaveJSProperty("value", 75);

    expect(await requests(page)).toEqual([{
        operation: "advise",
        sources: [source],
        goal: "smallest_size"
    }]);
});

test("keeps live progress and cancellation available through Queue", async ({ page }) => {
    const { panel, view } = await setup(page, "Archive contents", {
        deferred: ["inspect"]
    });

    await panel.getByLabel("Source archive").fill(archive);
    await submit(panel, "Run Inspection");

    await expect(
        view.locator(".fw-archive-progress")
    ).toContainText("50.0%");

    await page.getByRole("button", {
        name: /Queue/i
    }).click();

    const queue = page.locator("#queue-view");

    await expect(queue).toBeVisible();
    await expect(view).toBeHidden();

    await expect(queue).toContainText("Inspect Archive");

    await queue.getByRole("button", {
        name: "Cancel",
        exact: true
    }).click();

    await expect(queue).toContainText("Operation cancelled.");

    await page.getByRole("button", {
        name: /Archives/i
    }).click();

    await expect(
        view.locator(".fw-archive-progress-status")
    ).toHaveText("Cancelled");

    await expect(
        panel.locator(".fw-archive-message").last()
    ).toHaveText("Operation cancelled.");

    const activeJob = await page.evaluate(
        () => window.FileWorksArchiveForms.activeJob()
    );

    expect(activeJob).toBeNull();
});

test("restores form availability after backend failures", async ({ page }) => {
    const { panel } = await setup(page, "Archive contents", {
        responses: {
            inspect: {
                ok: false,
                error: "Invalid archive format",
                progress: { status: "failed" }
            }
        }
    });

    await panel.getByLabel("Source archive").fill(archive);

    await submit(panel, "Run Inspection");

    await expect(
        panel.locator(".fw-archive-message").last()
    ).toHaveText("Invalid archive format");

    await expect(
        panel.getByRole("button", {
            name: "Run Inspection"
        })
    ).toBeEnabled();

    await page.evaluate(data => {
        window.__fwArchiveMock.responses.inspect = {
            data: {
                operation: "inspect",
                archive: data
            }
        };
    }, archiveReport([entry("data.txt")]));

    await submit(panel, "Run Inspection");

    await expect(
        panel.locator(".fw-archive-result")
    ).toContainText("data.txt");

    expect(await requests(page)).toHaveLength(2);
});

test("preserves manually entered paths when file selection is cancelled", async ({ page }) => {
    const { panel } = await setup(page, "Archive contents", {
        selections: [null]
    });

    const input = panel.getByLabel("Source archive");

    await input.fill(archive);

    await submit(panel, "Browse");

    await expect.poll(() => page.evaluate(
        () => window.__fwArchiveMock.pickerCalls.length
    )).toBe(1);

    await expect(input).toHaveValue(archive);

    await expect(
        panel.getByRole("button", { name: "Browse" })
    ).toBeEnabled();

    expect(await requests(page)).toHaveLength(0);
});

test("renders untrusted archive entry names as inert text", async ({ page }) => {
    await page.addInitScript(() => {
        window.__fwSecurityProbe = false;
    });

    const maliciousName =
        '<img id="fw-security-probe" src="invalid" ' +
        'onerror="window.__fwSecurityProbe=true">';

    const { panel } = await setup(
        page,
        "Archive contents",
        {
            responses: {
                inspect: {
                    data: {
                        operation: "inspect",
                        archive: archiveReport([
                            entry(maliciousName)
                        ])
                    }
                }
            }
        }
    );

    await panel.getByLabel("Source archive").fill(archive);

    await submit(panel, "Run Inspection");

    const result = panel.locator(".fw-archive-result");

    await expect(result.locator("tbody tr"))
        .toHaveCount(1);

    await expect(result).toContainText(maliciousName);

    await expect(
        page.locator("#fw-security-probe")
    ).toHaveCount(0);

    expect(await page.evaluate(
        () => window.__fwSecurityProbe
    )).toBe(false);
});

test("archive folder browsing stays within the inspected listing", async ({page}) => {
    const {panel} = await setup(page, "Archive contents", {
        responses: {inspect:{data:{operation:"inspect",archive:archiveReport([
            entry("Docs/notes.txt"), entry("Images/photo.jpg")
        ])}}}
    });
    await panel.getByLabel("Source archive").fill(archive);
    await submit(panel, "Run Inspection");
    await submit(panel, "Browse folders");
    const browser = panel.locator(".fw-folder-entries");
    await submit(browser, "Docs/");
    await expect(browser).toContainText("notes.txt");
    await expect(browser).not.toContainText("photo.jpg");
    await submit(browser, "Parent directory");
    await expect(browser).toContainText("Images/");
});
