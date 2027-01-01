"use strict";

let lastCalculatedHash = "";

function bindTool(formId, resultId, callback) {
    const form = byId(formId);
    const result = byId(resultId);
    const submit = form.querySelector('[type="submit"]');

    if (!explorerInvoke) {
        submit.disabled = true;
        result.textContent =
            fwText("Available in the desktop application.");
    }

    form.addEventListener("submit", async event => {
        event.preventDefault();

        if (!explorerInvoke || submit.disabled) return;

        submit.disabled = true;
        result.textContent = fwText("Processing...");

        try {
            await callback(result);
        } catch (error) {
            result.textContent = fwText("Error: {}", fwText(String(error)));
        } finally {
            submit.disabled = false;
        }
    });
}

bindTool("hash-form", "hash-result", async result => {
    lastCalculatedHash = "";
    byId("copy-hash").disabled = true;

    const algorithm = byId("hash-algorithm").value;
    const response = await explorerInvoke(
        "calculate_file_hash",
        {
            path: byId("hash-path").value,
            algorithm,
            expected: byId("expected-hash").value
        }
    );

    lastCalculatedHash = response.hash;
    result.textContent = (algorithm === "sha256" ? "SHA-256" : "BLAKE3") + "\n" + response.hash;

    if (response.matches_expected !== null) {
        result.textContent += response.matches_expected
            ? fwText("\n\nVerification: MATCH")
            : fwText("\n\nVerification: MISMATCH");
    }

    byId("copy-hash").disabled = false;
});

bindTool("compare-form", "compare-result", async result => {
    const identical = await explorerInvoke(
        "compare_file_contents",
        {
            first: byId("compare-first").value,
            second: byId("compare-second").value
        }
    );

    result.textContent = identical
        ? fwText("IDENTICAL\nThe files have identical contents.")
        : fwText("DIFFERENT\nThe file contents do not match.");
});

bindTool("duplicates-form", "duplicates-result", async result => {
    byId("duplicate-groups").replaceChildren();

    const response = await explorerInvoke(
        "scan_duplicates",
        {
            root: byId("duplicates-root").value,
            algorithm: byId("duplicates-algorithm").value
        }
    );

    result.textContent = [
        fwText("Scanned files: {}", (response.scanned_files)),
        fwText("Duplicate groups: {}", (response.groups.length)),
        fwText("Redundant files: {}", (response.redundant_files)),
        fwText("Logical redundant space: {} bytes", (response.redundant_bytes)),
        fwText("Scan errors: {}", (response.errors)),
        response.errors
            ? fwText("Warning: scan results may be incomplete.")
            : "",
        fwText("No files were deleted.")
    ].filter(Boolean).join("\n");

    for (const [index, group] of response.groups.entries()) {
        const card = document.createElement("article");
        card.className = "duplicate-group";

        const title = document.createElement("h3");
        title.textContent =
            fwText("Group {} · {} files", (index + 1), (group.paths.length));

        card.append(title);

        const details = document.createElement("pre");

        details.textContent =
            fwText("Size: {} bytes\nHash: {}", (group.size), (group.hash));

        card.append(details);

        for (const path of group.paths) {
            const item = document.createElement("p");
            item.textContent = path;
            card.append(item);
        }

        byId("duplicate-groups").append(card);
    }
});

document.querySelectorAll("[data-use-selection]")
    .forEach(button => {
        button.disabled = !explorerInvoke;

        button.addEventListener("click", () => {
            const selected = activeExplorerPanel?.selected;

            if (!selected?.path || selected.kind !== "file") {
                window.alert(fwText("Select a file in File Explorer first."));
                return;
            }

            byId(button.dataset.useSelection).value =
                selected.path;
        });
    });

byId("use-current-directory").disabled = !explorerInvoke;

byId("use-current-directory").addEventListener("click", () => {
    const path = activeExplorerPanel?.current;

    if (path) {
        byId("duplicates-root").value = path;
    }
});

byId("copy-hash").addEventListener("click", async () => {
    if (!lastCalculatedHash) return;

    try {
        await navigator.clipboard.writeText(lastCalculatedHash);

        byId("copy-hash").textContent = fwText("Copied");

        setTimeout(() => {
            byId("copy-hash").textContent = fwText("Copy checksum");
        }, 1500);
    } catch {
        window.alert(
            fwText("Clipboard unavailable. Select and copy the hash manually.")
        );
    }
});

// Explicit handoff only: prefill a path, never start a scan or replace a report.
function openStorageDirectory(path) {
    const disk = globalThis.FileonautStorageDisk;
    const studio = globalThis.FileonautStorageStudio?.controller();
    if (!explorerInvoke || !studio || !disk?.canPrefill(path, disk.session.snapshot())) return false;
    selectPage("storage-studio");
    return studio.open("disk") && disk.prefill(path);
}
const analyzeCurrent = byId("analyze-current-directory");
const openAnalysis = byId("open-storage-analysis");
function syncStorageShortcuts() {
    const disk = globalThis.FileonautStorageDisk;
    const state = disk?.session.snapshot();
    analyzeCurrent.disabled = !explorerInvoke || !!activeExplorerPanel?.busy ||
        !disk?.canPrefill(activeExplorerPanel?.current, state);
    openAnalysis.disabled = !explorerInvoke || !disk?.canPrefill(byId("duplicates-root").value, state);
}
analyzeCurrent.addEventListener("click", () => openStorageDirectory(activeExplorerPanel?.current));
openAnalysis.addEventListener("click", () => openStorageDirectory(byId("duplicates-root").value));
document.addEventListener("fileworks:selection", syncStorageShortcuts);
byId("duplicates-root").addEventListener("input", syncStorageShortcuts);
byId("use-current-directory").addEventListener("click", syncStorageShortcuts);
globalThis.FileonautStorageDisk?.session.subscribe(syncStorageShortcuts);
syncStorageShortcuts();
