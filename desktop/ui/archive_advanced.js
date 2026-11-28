(() => {
    "use strict";

    const ui = globalThis.FileWorksArchiveForms;

    const diffMatches = new Set([
        "MetadataMatch",
        "ContentMatch"
    ]);

    function filteredTable(
        root, headers, rows, renderRow, filters, initial
    ) {
        const filter = ui.selectField(
            "Show entries",
            filters.map(item => [item[0], item[1]]),
            initial
        );

        const body = ui.element("div", "fw-archive-filtered-table");

        function render() {
            const selected = filters.find(
                item => item[0] === filter.input.value
            );

            const visible = selected
                ? rows.filter(selected[2])
                : rows;

            body.replaceChildren();

            ui.table(body, headers, visible, renderRow);
        }

        filter.input.addEventListener("change", render);

        root.append(filter.row, body);

        render();
    }

    function note(root, text) {
        root.append(ui.element(
            "p",
            "fw-archive-muted",
            text
        ));
    }

    function outcome(root, text, successful) {
        const node = ui.element(
            "p",
            "fw-archive-outcome",
            text
        );

        node.dataset.state = successful
            ? "success"
            : "warning";

        root.append(node);
    }

    // Archive Diff
    ui.registerPanel("diff", root => {
        const left = ui.pathField("Left archive", {
            picker: "open"
        });

        const right = ui.pathField("Right archive", {
            picker: "open"
        });

        const mode = ui.selectField("Comparison mode", [
            ["quick", "Quick — metadata and available CRC32"],
            ["deep", "Deep — SHA-256 file contents"]
        ], "quick");

        note(
            root,
            "Quick comparison does not prove content equality. " +
            "Deep comparison reads every file in both archives."
        );

        left.input.dataset.archiveHandoff = "left";
        right.input.dataset.archiveHandoff = "right";

        ui.mountForm(root, {
            fields: [left, right, mode],
            submit: "Compare Archives",

            request: () => ui.buildRequest("diff", {
                left: left.input.value,
                right: right.input.value,
                deep: mode.input.value === "deep"
            }),

            render: (result, data) => {
                let message;

                if (data.has_differences) {
                    message = "Archive differences detected.";
                } else if (data.deep) {
                    message = "Compared paths and file contents match.";
                } else {
                    message = "No known differences. Content equality is unproven.";
                }

                outcome(
                    result,
                    message,
                    data.deep && !data.has_differences
                );

                ui.summary(result, [
                    ["Mode", data.deep ? "Deep" : "Quick"],
                    ["Left format", data.left_format],
                    ["Right format", data.right_format],
                    ["Added", data.added],
                    ["Removed", data.removed],
                    ["Changed", data.changed],
                    ["Metadata matches", data.metadata_matches],
                    ["Content matches", data.content_matches],
                    ["Unverified", data.unverified],
                    ["Left size", ui.bytes(data.left_bytes)],
                    ["Right size", ui.bytes(data.right_bytes)],
                    ["Size delta", `${data.size_delta} B`],
                    ["Left integrity", data.left_integrity],
                    ["Right integrity", data.right_integrity]
                ]);

                filteredTable(
                    result,
                    ["Path", "Status", "Left size", "Right size"],
                    data.entries || [],
                    entry => [
                        entry.name,
                        entry.kind,
                        ui.bytes(entry.left?.bytes),
                        ui.bytes(entry.right?.bytes)
                    ],
                    [
                        ["all", "All entries", () => true],

                        [
                            "differences",
                            "Differences only",
                            entry => !diffMatches.has(entry.kind)
                                && entry.kind !== "SameSizeUnverified"
                        ],

                        [
                            "matches",
                            "Matching entries",
                            entry => diffMatches.has(entry.kind)
                        ],

                        [
                            "unverified",
                            "Unverified entries",
                            entry => entry.kind === "SameSizeUnverified"
                        ]
                    ],
                    data.has_differences ? "differences" : "all"
                );
            }
        });
    });

    // Verified Archive
    ui.registerPanel("verified", root => {
        note(
            root,
            "SHA-256 manifests verify recorded file contents. " +
            "They do not authenticate the author or prove that files are safe."
        );

        const createSection = ui.element(
            "section", "fw-archive-subsection"
        );

        createSection.append(
            ui.element("h3", "", "Create Manifest")
        );

        const source = ui.pathField("Source archive", {
            picker: "open"
        });

        const destination = ui.pathField(
            "Manifest destination (optional)",
            {
                picker: "save",
                placeholder: "Leave empty for automatic filename"
            }
        );

        source.input.dataset.archiveHandoff = "manifestSource";
        destination.input.dataset.archiveHandoff = "destination";

        ui.mountForm(createSection, {
            fields: [source, destination],
            submit: "Create Manifest",

            request: () => ui.buildRequest("manifest_create", {
                source: source.input.value,
                destination: destination.input.value
            }),

            render: (result, data) => {
                outcome(result, "Manifest created.", true);

                ui.summary(result, [
                    ["Destination", data.destination],
                    ["Entries", data.entries],
                    ["Algorithm", data.algorithm],
                    ["Manifest size", ui.bytes(data.manifest_bytes)]
                ]);

                note(
                    result,
                    "Keep the manifest in a trusted location."
                );
            }
        });

        const verifySection = ui.element(
            "section", "fw-archive-subsection"
        );

        verifySection.append(
            ui.element("h3", "", "Verify Archive")
        );

        const verifySource = ui.pathField("Source archive", {
            picker: "open"
        });

        const manifest = ui.pathField("Verification manifest", {
            picker: "open"
        });

        ui.mountForm(verifySection, {
            fields: [verifySource, manifest],
            submit: "Verify Archive",

            request: () => ui.buildRequest("manifest_verify", {
                source: verifySource.input.value,
                manifest: manifest.input.value
            }),

            render: (result, data) => {
                outcome(
                    result,
                    data.verified
                        ? "Archive matches the manifest."
                        : "Verification differences detected.",
                    data.verified
                );

                const counts = data.counts;

                ui.summary(result, [
                    ["Verified", counts.verified],
                    ["Modified", counts.modified],
                    ["Missing", counts.missing],
                    ["Unexpected", counts.unexpected],
                    ["Type changed", counts.type_changed],
                    ["Size changed", counts.size_changed],
                    ["Expected format", data.expected_format],
                    ["Actual format", data.actual_format],
                    ["Expected size", ui.bytes(data.expected_bytes)],
                    ["Actual size", ui.bytes(data.actual_bytes)],
                    [
                        "Format changed",
                        data.format_changed ? "Yes" : "No"
                    ]
                ]);

                filteredTable(
                    result,
                    ["Path", "Status", "Expected size", "Actual size"],
                    data.entries || [],
                    entry => [
                        entry.path,
                        entry.kind,
                        ui.bytes(entry.expected_bytes),
                        ui.bytes(entry.actual_bytes)
                    ],
                    [
                        ["all", "All entries", () => true],

                        [
                            "differences",
                            "Differences only",
                            entry => entry.kind !== "Verified"
                        ],

                        [
                            "verified",
                            "Verified entries",
                            entry => entry.kind === "Verified"
                        ]
                    ],
                    data.verified ? "all" : "differences"
                );
            }
        });

        root.append(createSection, verifySection);
    });

    // Extraction Simulator
    ui.registerPanel("simulate", root => {
        const source = ui.pathField("Source archive", {
            picker: "open"
        });

        const destination = ui.pathField("New destination path", {
            picker: "destination"
        });

        note(
            root,
            "Simulation is read-only. Disk space and destination " +
            "availability may change before extraction."
        );

        source.input.dataset.archiveHandoff = "source";
        destination.input.dataset.archiveHandoff = "destination";

        ui.mountForm(root, {
            fields: [source, destination],
            submit: "Simulate Extraction",

            request: () => ui.buildRequest("simulate", {
                source: source.input.value,
                destination: destination.input.value
            }),

            render: (result, data) => {
                outcome(
                    result,
                    data.can_attempt_extraction
                        ? "Extraction can be attempted."
                        : "Extraction is currently blocked.",
                    data.can_attempt_extraction
                );

                const space = data.space;

                ui.summary(result, [
                    ["Destination", data.destination],
                    ["Destination status", data.destination_status],
                    ["Files to create", data.planned_files],
                    ["Directories to create", data.planned_directories],
                    ["Required space", ui.bytes(space.required_bytes)],
                    ["Available space", ui.bytes(space.available_bytes)],
                    ["Reserved space", ui.bytes(space.reserved_bytes)],
                    ["Usable space", ui.bytes(space.usable_bytes)],
                    ["Missing space", ui.bytes(space.missing_bytes)],
                    ["Integrity", data.archive.integrity],
                    [
                        "Format mismatch",
                        data.format_mismatch ? "Detected" : "Not detected"
                    ]
                ]);

                ui.table(
                    result,
                    ["Archive path", "Type", "Original size"],
                    data.archive.entries || [],
                    entry => [
                        entry.name,
                        entry.directory ? "Directory" : "File",
                        ui.bytes(entry.original_bytes)
                    ]
                );

                note(
                    result,
                    "No output was created. The simulation does not " +
                    "guarantee that extraction will succeed."
                );
            }
        });
    });

    // Compression Advisor
    ui.registerPanel("advise", root => {
        const sources = ui.pathField("Source files and folders", {
            picker: "open",
            multiple: true,
            placeholder: "One absolute path per line"
        });

        const goal = ui.selectField("Optimization goal", [
            ["compatibility", "Maximum compatibility"],
            ["speed", "Fast compression"],
            ["smallest_size", "Smallest estimated size"],
            ["unix_compatibility", "Unix compatibility"]
        ], "compatibility");

        note(
            root,
            "FileWorks samples source data to estimate compression. " +
            "No archive is created during analysis."
        );

        sources.input.dataset.archiveHandoff = "sources";

        ui.mountForm(root, {
            fields: [sources, goal],
            submit: "Analyze Compression",

            request: () => ui.buildRequest("advise", {
                sources: sources.input.value,
                goal: goal.input.value
            }),

            render: (result, data) => {
                ui.summary(result, [
                    ["Recommended format", data.format.toUpperCase()],
                    ["Compression", data.compression],
                    ["Original size", ui.bytes(data.original_bytes)],
                    [
                        "Estimated payload size",
                        ui.bytes(data.estimated_payload_bytes)
                    ],
                    [
                        "Estimated saved space",
                        ui.bytes(data.estimated_saved_bytes)
                    ],
                    ["Files", data.files],
                    ["Directories", data.directories],
                    ["Sampled files", data.sampled_files],
                    ["Sampled data", ui.bytes(data.sampled_bytes)],
                    ["Represented data", ui.bytes(data.represented_bytes)]
                ]);

                const savings = data.estimated_savings_percent;

                if (Number.isFinite(savings)) {
                    const meter = ui.element(
                        "progress", "fw-archive-savings"
                    );

                    meter.max = 100;
                    meter.value = Math.max(0, Math.min(100, savings));

                    meter.setAttribute(
                        "aria-label",
                        "Estimated space savings"
                    );

                    result.append(
                        ui.element(
                            "p", "",
                            `Estimated savings: ${savings.toFixed(2)}%`
                        ),
                        meter
                    );
                }

                if (Number.isFinite(data.sample_coverage_percent)) {
                    note(
                        result,
                        `Sample coverage: ${
                            data.sample_coverage_percent.toFixed(2)
                        }% of original bytes.`
                    );
                }

                if (data.expansion_policy_fallback) {
                    outcome(
                        result,
                        "Store recommended due to expansion safety policy.",
                        false
                    );
                }

                note(
                    result,
                    "Estimates exclude archive headers and metadata. " +
                    "Actual compression results may differ."
                );
            }
        });
    });
})();
