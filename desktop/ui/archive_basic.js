var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";

    const ui = globalThis.FileWorksArchiveForms;

    function renderArchive(root, archive) {
        ui.summary(root, [
            [fwText("Format"), archive.format],
            [fwText("Archive size"), ui.bytes(archive.archive_bytes)],
            [fwText("Original size"), ui.bytes(archive.original_bytes)],
            [fwText("Files"), archive.files],
            [fwText("Directories"), archive.directories],
            [fwText("Integrity"), archive.integrity]
        ]);

        ui.table(
            root,
            [fwText("Path"), fwText("Type"), fwText("Original size"), fwText("Compressed size"), "CRC32"],
            archive.entries || [],
            entry => [
                entry.name,
                entry.directory ? fwText("Directory") : fwText("File"),
                ui.bytes(entry.original_bytes),
                ui.bytes(entry.compressed_bytes),
                entry.crc32 == null
                    ? "—"
                    : entry.crc32.toString(16).padStart(8, "0")
            ]
        );
    }

    ui.registerPanel("create", root => {
        const sources = ui.pathField(fwText("Source files and folders"), {
            multiple: true,
            picker: "open",
            placeholder: fwText("One absolute path per line")
        });

        const destination = ui.pathField(fwText("Destination archive"), {
            picker: "save",
            placeholder: "D:\\Backups\\archive.zip"
        });

        const format = ui.selectField(fwText("Archive format"), [
            ["zip", "ZIP"],
            ["tar", "TAR"],
            ["tar_gz", "TAR.GZ"],
            ["gzip", "GZIP"]
        ], "zip");

        const compression = ui.selectField(fwText("Compression level"), [
            ["store", fwText("Store — no compression")],
            ["fast", fwText("Fast")],
            ["balanced", fwText("Balanced")],
            ["maximum", fwText("Maximum")]
        ], "balanced");

        let previousLevel = "balanced";

        format.input.addEventListener("change", () => {
            if (format.input.value === "tar") {
                previousLevel = compression.input.value;
                compression.input.value = "store";
                compression.input.disabled = true;
            } else if (compression.input.disabled) {
                compression.input.disabled = false;
                compression.input.value = previousLevel;
            }
        });

        root.append(ui.element(
            "p",
            "fw-archive-muted",
            fwText("Existing destination files will not be overwritten.")
        ));

        sources.input.dataset.archiveHandoff = "sources";
        destination.input.dataset.archiveHandoff = "destination";

        ui.mountForm(root, {
            fields: [sources, format, compression, destination],
            submit: fwText("Create Archive"),

            request: () => ui.buildRequest("create", {
                sources: sources.input.value,
                destination: destination.input.value,
                format: format.input.value,
                compression: compression.input.value
            }),

            render: (result, data) => {
                ui.summary(result, [
                    [fwText("Destination"), data.destination],
                    [fwText("Format"), data.format],
                    [fwText("Entries"), data.entries],
                    [fwText("Original size"), ui.bytes(data.original_bytes)],
                    [fwText("Archive size"), ui.bytes(data.archive_bytes)]
                ]);
            }
        });
    });

    ui.registerPanel("extract", root => {
        const source = ui.pathField(fwText("Source archive"), {
            picker: "open",
            placeholder: "D:\\Backups\\archive.zip"
        });

        const destination = ui.pathField(fwText("New destination path"), {
            picker: "destination",
            placeholder: "D:\\Backups\\Extracted"
        });

        root.append(ui.element(
            "p",
            "fw-archive-muted",
            fwText("Select a new destination. Existing files and folders are not overwritten. GZIP creates a single output file.")
        ));

        source.input.dataset.archiveHandoff = "source";
        destination.input.dataset.archiveHandoff = "destination";

        ui.mountForm(root, {
            fields: [source, destination],
            submit: fwText("Extract Archive"),

            request: () => ui.buildRequest("extract", {
                source: source.input.value,
                destination: destination.input.value
            }),

            render: (result, data) => {
                ui.summary(result, [
                    [fwText("Destination"), data.destination],
                    [fwText("Format"), data.format],
                    [fwText("Result"), fwText("Extraction completed")]
                ]);
            }
        });
    });

    ui.registerPanel("inspect", root => {
        const source = ui.pathField(fwText("Source archive"), {
            picker: "open"
        });

        const mode = ui.selectField(fwText("Inspection mode"), [
            ["inspect", fwText("Inspect archive")],
            ["verify", fwText("Verify archive integrity")],
            ["hash", fwText("Calculate SHA-256 hashes")]
        ], "inspect");

        root.append(ui.element(
            "p",
            "fw-archive-muted",
            fwText("Inspection does not necessarily verify file contents. Plain TAR has no per-file content checksum.")
        ));

        source.input.dataset.archiveHandoff = "source";

        ui.mountForm(root, {
            fields: [source, mode],
            submit: fwText("Run Inspection"),

            request: () => ui.buildRequest("inspect", {
                source: source.input.value,
                mode: mode.input.value
            }),

            render: (result, data) => {
                renderArchive(result, data.archive);

                if (Array.isArray(data.hashes)) {
                    result.append(ui.element(
                        "h3", "", fwText("SHA-256 hashes")
                    ));

                    ui.table(
                        result,
                        [fwText("Path"), "SHA-256"],
                        data.hashes,
                        entry => [entry.name, entry.sha256]
                    );
                }
            }
        });
    });

    ui.registerPanel("xray", root => {
        const source = ui.pathField(fwText("Source archive"), {
            picker: "open"
        });

        const verify = ui.checkboxField(
            fwText("Verify archive checksums where supported")
        );

        root.append(ui.element(
            "p",
            "fw-archive-muted",
            fwText("X-Ray is a heuristic risk analysis, not an antivirus scan. No findings does not guarantee that an archive is safe.")
        ));

        source.input.dataset.archiveHandoff = "source";

        ui.mountForm(root, {
            fields: [source, verify],
            submit: fwText("Run X-Ray"),

            request: () => ui.buildRequest("xray", {
                source: source.input.value,
                verify: verify.input.checked
            }),

            render: (result, data) => {
                ui.summary(result, [
                    [fwText("Finding groups"), data.finding_groups],
                    [
                        fwText("Format mismatch"),
                        data.format_mismatch ? fwText("Detected") : fwText("Not detected")
                    ],
                    [fwText("Integrity"), data.archive.integrity]
                ]);

                for (const finding of data.findings || []) {
                    const card = ui.element(
                        "section", "fw-archive-finding"
                    );

                    const title = ui.element(
                        "h3",
                        "",
                        `${fwText(finding.severity)} — ${fwText(finding.kind)}`
                    );

                    card.append(
                        title,
                        ui.element(
                            "p",
                            "fw-archive-muted",
                            fwText("{} affected entries", (finding.count))
                        )
                    );

                    const examples = ui.element("ul");

                    for (const example of finding.examples || []) {
                        examples.append(ui.element("li", "", example));
                    }

                    card.append(examples);
                    result.append(card);
                }

                if (!data.findings?.length) {
                    result.append(ui.element(
                        "p", "", fwText("No heuristic findings.")
                    ));
                }

                renderArchive(result, data.archive);
            }
        });
    });
})();
