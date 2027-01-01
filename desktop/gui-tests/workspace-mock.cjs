"use strict";

async function installWorkspaceMock(page, selections = [], deliveryOptions = {}) {
    await page.addInitScript(({ selections, deliveryOptions }) => {
        const home = "C:\\Documents";

        const mock = {
            selections: [...selections],
            calls: [],
            pickers: []
        };

        window.__fwWorkspaceMock = mock;

        function select(command, options) {
            mock.pickers.push({ command, options });

            const selected = mock.selections.shift() ?? null;

            if (selected?.error) {
                throw new Error(selected.error);
            }

            return selected;
        }

        window.__TAURI__ = {
            dialog: {
                async open(options) {
                    return select("open", options);
                },

                async save(options) {
                    return select("save", options);
                }
            },

            core: {
                async invoke(command, args = {}) {
                    mock.calls.push({ command, args });

                    if (mock.handlers?.[command]) return mock.handlers[command](args);
                    switch (command) {
                        case "recycle_supported":
                            return deliveryOptions.recycle === true;

                        case "fw_copy_limit":
                        case "fw_last_copy":
                            return null;

                        case "app_version":
                            return "1.0.0";

                        case "home_directory":
                            return home;

                        case "startup_location":
                            return null;

                        case "delivery_startup":
                            return deliveryOptions.location ?? null;

                        case "signed_update_available":
                            return deliveryOptions.updates ?? false;

                        case "list_directory":
                            return {
                                path: args.path,
                                parent: null,
                                skipped: 0,
                                entries: [{
                                    name: "data.txt",
                                    path: `${args.path}\\data.txt`,
                                    kind: "file",
                                    bytes: 128,
                                    modified: null
                                }]
                            };

                        case "calculate_file_hash":
                            return {
                                hash: "ab".repeat(32),
                                matches_expected: null
                            };

                        case "compare_file_contents":
                            return true;

                        case "scan_duplicates":
                            return {
                                scanned_files: 2,
                                groups: [],
                                redundant_files: 0,
                                redundant_bytes: 0,
                                errors: 0
                            };

                        case "list_operation_history":
                            return [{
                                id: "op-test-copy",
                                kind: "Copy",
                                outcome: "Completed",
                                source: `${home}\\data.txt`,
                                destination: "D:\\Backup\\data.txt",
                                backup: null,
                                started_at: 1700000000,
                                message: "",
                                actions: ["inspect", "undo-copy"]
                            }];

                        default:
                            throw new Error(
                                `Unsupported test command: ${command}`
                            );
                    }
                }
            }
        };
    }, { selections, deliveryOptions });
}

module.exports = { installWorkspaceMock };
