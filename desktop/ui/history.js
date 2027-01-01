"use strict";

let historyEntries = [];
let historyLoading = false;
let recoveryRunning = false;
let historyPathFilter = null;

const recoveryLabels = {
    inspect: fwText("Inspect operation"),
    "acknowledge-archive": fwText("Acknowledge unresolved record"),
    "undo-copy": fwText("Undo copy"),
    "undo-move": fwText("Undo move"),
    "undo-overwrite": fwText("Undo overwrite"),
    "finalize-move": fwText("Finalize cross-volume move")
};

function updateRecoveryForm() {
    const action = byId("recovery-action").value;

    const needsTarget = [
        "undo-copy",
        "undo-overwrite",
        "finalize-move"
    ].includes(action);

    const mutates = Boolean(action && action !== "inspect");

    byId("recovery-target-area").hidden = !needsTarget;
    byId("recovery-target").required = needsTarget;

    byId("recovery-confirm-area").hidden = !mutates;
    byId("recovery-confirm").required = mutates;

    byId("execute-recovery").disabled =
        !explorerInvoke ||
        !action ||
        recoveryRunning ||
        (mutates && !byId("recovery-confirm").checked);
}

// Windows journals can contain extended paths. Keep the stored paths intact.
function historyDisplayPath(path) {
    if (/^\\\\\?\\UNC\\/i.test(path)) return "\\\\" + path.slice(8);
    if (/^\\\\\?\\[a-z]:\\/i.test(path)) return path.slice(4);
    return path;
}

function selectHistoryEntry(entry) {
    if (recoveryRunning) return;

    byId("recovery-id").value = entry.id;

    byId("recovery-context").textContent = [
        fwText("Operation: {}", fwText(entry.kind)),
        fwText("Status: {}", fwText(entry.outcome)),
        ...(entry.archive_inputs?.length
            ? entry.archive_inputs.map(path => fwText("Input: {}", historyDisplayPath(path)))
            : [fwText("Source: {}", historyDisplayPath(entry.source))]),
        entry.destination
            ? fwText("Destination: {}", historyDisplayPath(entry.destination)) : "",
        entry.backup
            ? fwText("Backup: {}", historyDisplayPath(entry.backup)) : ""
    ].filter(Boolean).join("\n");

    const select = byId("recovery-action");

    select.replaceChildren();

    for (const action of entry.actions) {
        const option = document.createElement("option");
        option.value = action;
        option.textContent = recoveryLabels[action] || action;
        select.append(option);
    }

    byId("recovery-target").value = "";
    byId("recovery-confirm").checked = false;

    byId("recovery-result").textContent =
        fwText("No action performed.");

    openWorkspacePage("recovery");
    updateRecoveryForm();
}

function filterHistoryByPath(path, directory) {
    byId("history-search").value = path;
    historyPathFilter = { path, directory };
    renderHistory();
}

function matchesHistoryPath(entry, filter) {
    const windows = /^[A-Za-z]:[\\/]|^\\\\/.test(filter.path);
    const normalize = path => {
        const normalized = windows ? historyDisplayPath(path).replaceAll("\\", "/").toLowerCase() : path;
        return normalized.replace(/\/+$/, "") || "/";
    };
    const query = normalize(filter.path);
    const prefix = query === "/" ? "/" : query + "/";
    return [entry.source, ...(entry.archive_inputs || []), entry.destination, entry.backup]
        .some(value => {
            if (!value) return false;
            const path = normalize(value);
            return path === query || (filter.directory && path.startsWith(prefix));
        });
}

const historyPageSize = 50;
let historyOffset = 0;

function renderHistory(offset = 0) {
    const list = byId("history-list");

    list.replaceChildren();

    const query = byId("history-search").value.toLowerCase();

    const pending = byId("history-pending").checked;
    const entries = historyEntries.filter(entry => {
        if (pending && !["Unresolved", "Unconfirmed"].includes(entry.outcome)) return false;
        if (!query && !historyPathFilter) return true;
        return historyPathFilter
        ? matchesHistoryPath(entry, historyPathFilter)
        :
        [
            entry.id,
            entry.kind, fwText(entry.kind),
            entry.outcome, fwText(entry.outcome),
            entry.source,
            ...(entry.archive_inputs || []),
            fwText.status(entry.message || ""),
            entry.destination || "",
            entry.backup || ""
        ].map(historyDisplayPath).join(" ").toLowerCase().includes(historyDisplayPath(query));
    });

    byId("history-status").textContent =
        fwText("{} of {} records", (entries.length), (historyEntries.length));

    historyOffset = offset < entries.length ? Math.max(0, offset) : 0;
    const end = Math.min(historyOffset + historyPageSize, entries.length);
    byId("history-pager").hidden = entries.length <= historyPageSize;
    byId("history-prev").disabled = historyOffset === 0;
    byId("history-next").disabled = end === entries.length;
    byId("history-range").textContent = entries.length ? `${historyOffset + 1}–${end}` : "";
    const fragment = document.createDocumentFragment();
    for (const entry of entries.slice(historyOffset, end)) {
        const card = document.createElement("article");

        card.className = "history-item";
        card.dataset.outcome = entry.outcome;

        const header = document.createElement("div");
        header.className = "tool-result-header";

        const title = document.createElement("strong");
        title.textContent = `${fwText(entry.kind)} · ${fwText(entry.outcome)}`;

        const button = document.createElement("button");

        button.textContent =
            entry.actions.length > 1 ? fwText("Inspect / Recover") : fwText("Inspect");

        button.addEventListener("click", () => {
            selectHistoryEntry(entry);
        });

        header.append(title, button);
        card.append(header);

        for (const line of [
            ...(entry.archive_inputs?.length
                ? entry.archive_inputs.map(historyDisplayPath)
                : [historyDisplayPath(entry.source)]),
            entry.destination ? `→ ${historyDisplayPath(entry.destination)}` : "",
            entry.backup ? fwText("Backup: {}", historyDisplayPath(entry.backup)) : "",
            new Date(entry.started_at * 1000).toLocaleString(globalThis.fileonautLocale),
            entry.id,
            fwText.status(entry.message || "")
        ]) {
            if (!line) continue;

            const text = document.createElement("p");
            text.textContent = line;
            card.append(text);
        }

        fragment.append(card);
    }
    list.append(fragment);
}

async function loadHistory() {
    if (!explorerInvoke) {
        byId("history-status").textContent =
            fwText("History is available in the desktop application.");
        return;
    }

    if (historyLoading) return;

    historyLoading = true;
    byId("refresh-history").disabled = true;

    try {
        historyEntries = await explorerInvoke(
            "list_operation_history"
        );

        renderHistory();
        if (activePage === "history") {
            byId("review-interruption").hidden = true;
            if (!queueRunning) savePreference("fileworks.queue.active", "no");
        }
    } catch (error) {
        historyEntries = [];
        renderHistory();
        byId("history-status").textContent = fwText("Error: {}", fwText(String(error)));
    } finally {
        historyLoading = false;
        byId("refresh-history").disabled = false;
    }
}

byId("recovery-form").addEventListener("submit", async event => {
    event.preventDefault();

    if (!explorerInvoke || recoveryRunning ||
        window.fileonautTrashRunning) return;

    const action = byId("recovery-action").value;
    const result = byId("recovery-result");

    if (!action) return;

    if (action !== "inspect") {
        if (!byId("recovery-confirm").checked) return;

        if (action === "acknowledge-archive"
            && !window.confirm(
                fwText("Close this unresolved record without verifying the original operation? No user files will be changed.")
            )) {
            return;
        }

        if (queueRunning) {
            result.textContent =
                fwText("Finish the operation queue before starting recovery.");
            return;
        }
    }

    recoveryRunning = true;
    window.fileonautRecoveryRunning = true;
    updateOperationButtons();
    updateRecoveryForm();

    const request = {
        id: byId("recovery-id").value,
        action,
        target: byId("recovery-target").value
    };

    const controls = byId("recovery-form")
        .querySelectorAll("input, select");

    controls.forEach(control => control.disabled = true);

    result.textContent = fwText("Processing...");

    try {
        const response = await explorerInvoke(
            "run_history_action",
            request
        );

        result.textContent =
            `${response.completed
                ? action === "acknowledge-archive"
                    ? fwText("Record acknowledged")
                    : fwText("Completed")
                : fwText("Incomplete")}\n\n` +
            response.message;

        if (action !== "inspect"
            && action !== "acknowledge-archive") {
            await refreshExplorerPanels();
        }

        await loadHistory();
    } catch (error) {
        result.textContent = fwText("Error: {}", fwText(String(error)));
    } finally {
        controls.forEach(control => control.disabled = false);

        recoveryRunning = false;
        window.fileonautRecoveryRunning = false;
        updateOperationButtons();
        byId("recovery-confirm").checked = false;

        updateRecoveryForm();
    }
});

byId("recovery-action").addEventListener("change", () => {
    byId("recovery-confirm").checked = false;
    updateRecoveryForm();
});

byId("recovery-confirm").addEventListener(
    "change", updateRecoveryForm
);

byId("refresh-history").addEventListener("click", loadHistory);

byId("history-search").addEventListener("input", () => {
    historyPathFilter = null;
    renderHistory();
});

byId("history-prev").onclick = () => renderHistory(historyOffset - historyPageSize);
byId("history-next").onclick = () => renderHistory(historyOffset + historyPageSize);
byId("history-pending").onchange = () => renderHistory();
function reviewQueueHistory() {
    historyPathFilter = null;
    byId("history-search").value = "";
    byId("history-pending").checked = false;
    openWorkspacePage("history");
}
byId("browse-recovery-operations").onclick = reviewQueueHistory;
byId("queue-history").onclick = reviewQueueHistory;
byId("review-interruption").onclick = reviewQueueHistory;
byId("review-interruption").hidden = readPreference("fileworks.queue.active","no") !== "yes";
byId("refresh-history").disabled = !explorerInvoke;
updateRecoveryForm();
