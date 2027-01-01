var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";

    const ui = globalThis.FileonautArchiveForms;

    const diffMatches = new Set([
        "MetadataMatch",
        "ContentMatch"
    ]);

    function filteredTable(
        root, headers, rows, renderRow, filters, initial
    ) {
        const filter = ui.selectField(
            fwText("Show entries"),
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
        const left = ui.pathField(fwText("Left archive"), {
            picker: "open"
        });

        const right = ui.pathField(fwText("Right archive"), {
            picker: "open"
        });

        const mode = ui.selectField(fwText("Comparison mode"), [
            ["quick", fwText("Quick — metadata and available CRC32")],
            ["deep", fwText("Deep — SHA-256 file contents")]
        ], "quick");

        note(
            root,
            fwText("Quick comparison does not prove content equality. ") +
            fwText("Deep comparison reads every file in both archives.")
        );

        left.input.dataset.archiveHandoff = "left";
        right.input.dataset.archiveHandoff = "right";

        ui.mountForm(root, {
            fields: [left, right, mode],
            submit: fwText("Compare Archives"),

            request: () => ui.buildRequest("diff", {
                left: left.input.value,
                right: right.input.value,
                deep: mode.input.value === "deep"
            }),

            render: (result, data) => {
                let message;

                if (data.has_differences) {
                    message = fwText("Archive differences detected.");
                } else if (data.deep) {
                    message = fwText("Compared paths and file contents match.");
                } else {
                    message = fwText("No known differences. Content equality is unproven.");
                }

                outcome(
                    result,
                    message,
                    data.deep && !data.has_differences
                );

                ui.summary(result, [
                    [fwText("Mode"), data.deep ? fwText("Deep") : fwText("Quick")],
                    [fwText("Left format"), data.left_format],
                    [fwText("Right format"), data.right_format],
                    [fwText("Added"), data.added],
                    [fwText("Removed"), data.removed],
                    [fwText("Changed"), data.changed],
                    [fwText("Metadata matches"), data.metadata_matches],
                    [fwText("Content matches"), data.content_matches],
                    [fwText("Unverified"), data.unverified],
                    [fwText("Left size"), ui.bytes(data.left_bytes)],
                    [fwText("Right size"), ui.bytes(data.right_bytes)],
                    [fwText("Size delta"), `${data.size_delta} B`],
                    [fwText("Left integrity"), data.left_integrity],
                    [fwText("Right integrity"), data.right_integrity]
                ]);

                filteredTable(
                    result,
                    [fwText("Path"), fwText("Status"), fwText("Left size"), fwText("Right size")],
                    data.entries || [],
                    entry => [
                        entry.name,
                        fwText(entry.kind),
                        ui.bytes(entry.left?.bytes),
                        ui.bytes(entry.right?.bytes)
                    ],
                    [
                        ["all", fwText("All entries"), () => true],

                        [
                            "differences",
                            fwText("Differences only"),
                            entry => !diffMatches.has(entry.kind)
                                && entry.kind !== "SameSizeUnverified"
                        ],

                        [
                            "matches",
                            fwText("Matching entries"),
                            entry => diffMatches.has(entry.kind)
                        ],

                        [
                            "unverified",
                            fwText("Unverified entries"),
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
            fwText("SHA-256 manifests verify recorded file contents. ") +
            fwText("They do not authenticate the author or prove that files are safe.")
        );

        const createSection = ui.element(
            "section", "fw-archive-subsection"
        );

        createSection.append(
            ui.element("h3", "", fwText("Create Manifest"))
        );

        const source = ui.pathField(fwText("Source archive"), {
            picker: "open"
        });

        const destination = ui.pathField(
            fwText("Manifest destination (optional)"),
            {
                picker: "save",
                placeholder: fwText("Leave empty for automatic filename")
            }
        );

        source.input.dataset.archiveHandoff = "manifestSource";
        destination.input.dataset.archiveHandoff = "destination";

        ui.mountForm(createSection, {
            fields: [source, destination],
            submit: fwText("Create Manifest"),

            request: () => ui.buildRequest("manifest_create", {
                source: source.input.value,
                destination: destination.input.value
            }),

            render: (result, data) => {
                outcome(result, fwText("Manifest created."), true);

                ui.summary(result, [
                    [fwText("Destination"), data.destination],
                    [fwText("Entries"), data.entries],
                    [fwText("Algorithm"), data.algorithm],
                    [fwText("Manifest size"), ui.bytes(data.manifest_bytes)]
                ]);

                note(
                    result,
                    fwText("Keep the manifest in a trusted location.")
                );
            }
        });

        const verifySection = ui.element(
            "section", "fw-archive-subsection"
        );

        verifySection.append(
            ui.element("h3", "", fwText("Verify Archive"))
        );

        const verifySource = ui.pathField(fwText("Source archive"), {
            picker: "open"
        });

        const manifest = ui.pathField(fwText("Verification manifest"), {
            picker: "open"
        });

        ui.mountForm(verifySection, {
            fields: [verifySource, manifest],
            submit: fwText("Verify Archive"),

            request: () => ui.buildRequest("manifest_verify", {
                source: verifySource.input.value,
                manifest: manifest.input.value
            }),

            render: (result, data) => {
                outcome(
                    result,
                    data.verified
                        ? fwText("Archive matches the manifest.")
                        : fwText("Verification differences detected."),
                    data.verified
                );

                const counts = data.counts;

                ui.summary(result, [
                    [fwText("Verified"), counts.verified],
                    [fwText("Modified"), counts.modified],
                    [fwText("Missing"), counts.missing],
                    [fwText("Unexpected"), counts.unexpected],
                    [fwText("Type changed"), counts.type_changed],
                    [fwText("Size changed"), counts.size_changed],
                    [fwText("Expected format"), data.expected_format],
                    [fwText("Actual format"), data.actual_format],
                    [fwText("Expected size"), ui.bytes(data.expected_bytes)],
                    [fwText("Actual size"), ui.bytes(data.actual_bytes)],
                    [
                        fwText("Format changed"),
                        data.format_changed ? fwText("Yes") : fwText("No")
                    ]
                ]);

                filteredTable(
                    result,
                    [fwText("Path"), fwText("Status"), fwText("Expected size"), fwText("Actual size")],
                    data.entries || [],
                    entry => [
                        entry.path,
                        fwText(entry.kind),
                        ui.bytes(entry.expected_bytes),
                        ui.bytes(entry.actual_bytes)
                    ],
                    [
                        ["all", fwText("All entries"), () => true],

                        [
                            "differences",
                            fwText("Differences only"),
                            entry => entry.kind !== "Verified"
                        ],

                        [
                            "verified",
                            fwText("Verified entries"),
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
        const source = ui.pathField(fwText("Source archive"), {
            picker: "open"
        });

        const destination = ui.pathField(fwText("New destination path"), {
            picker: "destination"
        });

        note(
            root,
            fwText("Simulation is read-only. Disk space and destination ") +
            fwText("availability may change before extraction.")
        );

        source.input.dataset.archiveHandoff = "source";
        destination.input.dataset.archiveHandoff = "destination";

        ui.mountForm(root, {
            fields: [source, destination],
            submit: fwText("Simulate Extraction"),

            request: () => ui.buildRequest("simulate", {
                source: source.input.value,
                destination: destination.input.value
            }),

            render: (result, data) => {
                outcome(
                    result,
                    data.can_attempt_extraction
                        ? fwText("Extraction can be attempted.")
                        : fwText("Extraction is currently blocked."),
                    data.can_attempt_extraction
                );

                const space = data.space;

                ui.summary(result, [
                    [fwText("Destination"), data.destination],
                    [fwText("Destination status"), data.destination_status],
                    [fwText("Files to create"), data.planned_files],
                    [fwText("Directories to create"), data.planned_directories],
                    [fwText("Required space"), ui.bytes(space.required_bytes)],
                    [fwText("Available space"), ui.bytes(space.available_bytes)],
                    [fwText("Reserved space"), ui.bytes(space.reserved_bytes)],
                    [fwText("Usable space"), ui.bytes(space.usable_bytes)],
                    [fwText("Missing space"), ui.bytes(space.missing_bytes)],
                    [fwText("Integrity"), data.archive.integrity],
                    [
                        fwText("Format mismatch"),
                        data.format_mismatch ? fwText("Detected") : fwText("Not detected")
                    ]
                ]);

                ui.table(
                    result,
                    [fwText("Archive path"), fwText("Type"), fwText("Original size")],
                    data.archive.entries || [],
                    entry => [
                        entry.name,
                        entry.directory ? fwText("Directory") : fwText("File"),
                        ui.bytes(entry.original_bytes)
                    ]
                );

                note(
                    result,
                    fwText("No output was created. The simulation does not ") +
                    fwText("guarantee that extraction will succeed.")
                );
            }
        });
    });

    // Compression Advisor
    ui.registerPanel("advise", root => {
        const sources = ui.pathField(fwText("Source files and folders"), {
            picker: "open",
            multiple: true,
            placeholder: fwText("One absolute path per line")
        });

        const goal = ui.selectField(fwText("Optimization goal"), [
            ["compatibility", fwText("Maximum compatibility")],
            ["speed", fwText("Fast compression")],
            ["smallest_size", fwText("Smallest estimated size")],
            ["unix_compatibility", fwText("Unix compatibility")]
        ], "compatibility");

        note(
            root,
            fwText("Fileonaut samples source data to estimate compression. ") +
            fwText("No archive is created during analysis.")
        );

        sources.input.dataset.archiveHandoff = "sources";

        ui.mountForm(root, {
            fields: [sources, goal],
            submit: fwText("Analyze Compression"),

            request: () => ui.buildRequest("advise", {
                sources: sources.input.value,
                goal: goal.input.value
            }),

            render: (result, data) => {
                ui.summary(result, [
                    [fwText("Recommended format"), data.format.toUpperCase()],
                    [fwText("Compression"), data.compression],
                    [fwText("Original size"), ui.bytes(data.original_bytes)],
                    [
                        fwText("Estimated payload size"),
                        ui.bytes(data.estimated_payload_bytes)
                    ],
                    [
                        fwText("Estimated saved space"),
                        ui.bytes(data.estimated_saved_bytes)
                    ],
                    [fwText("Files"), data.files],
                    [fwText("Directories"), data.directories],
                    [fwText("Sampled files"), data.sampled_files],
                    [fwText("Sampled data"), ui.bytes(data.sampled_bytes)],
                    [fwText("Represented data"), ui.bytes(data.represented_bytes)]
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
                        fwText("Estimated space savings")
                    );

                    result.append(
                        ui.element(
                            "p", "",
                            fwText("Estimated savings: {}%", (savings.toFixed(2)))
                        ),
                        meter
                    );
                }

                if (Number.isFinite(data.sample_coverage_percent)) {
                    note(
                        result,
                        fwText("Sample coverage: {}% of original bytes.", (data.sample_coverage_percent.toFixed(2)))
                    );
                }

                if (data.expansion_policy_fallback) {
                    outcome(
                        result,
                        fwText("Store recommended due to expansion safety policy."),
                        false
                    );
                }

                note(
                    result,
                    fwText("Estimates exclude archive headers and metadata. ") +
                    fwText("Actual compression results may differ.")
                );
            }
        });
    });
})();
