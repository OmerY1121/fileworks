"use strict";

const trashButton = byId("trash-button");
const trashDialog = byId("trash-dialog");

let recycleSupported = false;
let trashSource = null;

window.fileonautTrashRunning = false;

function updateTrashButton() {
    const selected = activeExplorerPanel?.selected;

    trashButton.disabled = !(
        recycleSupported &&
        !queueRunning &&
        !recoveryRunning &&
        !window.fileonautTrashRunning &&
        !activeExplorerPanel?.busy &&
        ((selected?.path && selected.kind === "file") ||
            (activeExplorerPanel?.marked.size > 1 && [...activeExplorerPanel.marked].every(item =>
                item.kind === "file" && item.path)))
    );
}

byId("explorer-view").addEventListener("keydown", event => {
    if (event.key !== "Delete" || event.repeat || event.shiftKey ||
        event.ctrlKey || event.altKey || event.metaKey || event.defaultPrevented ||
        !event.target.closest(".file-row.selected") || trashDialog.open) return;
    updateTrashButton();
    if (!trashButton.disabled) {
        event.preventDefault();
        trashButton.click();
    }
});

trashDialog.addEventListener("cancel", () => { trashSource = null; });

trashButton.addEventListener("click", () => {
    updateTrashButton();

    if (trashButton.disabled) return;

    trashSource = [...activeExplorerPanel.marked].map(item => item.path);

    byId("trash-source").textContent = trashSource.join("\n");
    trashDialog.showModal();
    byId("trash-cancel").focus();
});

byId("trash-cancel").addEventListener("click", () => {
    trashSource = null;
    trashDialog.close();
});

byId("trash-form").addEventListener("submit", async event => {
    event.preventDefault();

    if (
        !trashSource || !trashDialog.open || activeExplorerPanel?.busy ||
        activeExplorerPanel?.marked.size !== trashSource.length ||
        [...activeExplorerPanel.marked].some((item,i) => item.path !== trashSource[i]) ||
        !recycleSupported ||
        queueRunning ||
        recoveryRunning ||
        window.fileonautTrashRunning
    ) return;

    const sources = trashSource;

    window.fileonautTrashRunning = true;

    trashDialog.close();
    trashSource = null;

    updateOperationButtons();
    updateTrashButton();

    showOperationMessage(
        fwText("Waiting for Windows Recycle Bin..."),
        false
    );

    const meter=fwTransfers.track(fwText("Recycle Bin"),fwText("{} items",sources.length),"trash",sources.length,true);
    let done = 0;
    try {
        for (const source of sources) {
            const message = await explorerInvoke("recycle_file", { source });
            meter.report(++done);
            showOperationMessage(sources.length === 1 ? fwText.status(message)
                : fwText("Moved to Recycle Bin: {} / {}", done, sources.length), true);
        }
    } catch (error) {
        showOperationMessage((sources.length > 1 ? fwText("Moved to Recycle Bin: {} / {}", done, sources.length) + " · " : "") + fwText.status(String(error)), false);
    } finally {
        meter.finish();
        await refreshExplorerPanels();

        window.fileonautTrashRunning = false;

        updateOperationButtons();
        updateTrashButton();
    }
});

document.addEventListener(
    "fileworks:selection",
    updateTrashButton
);

document.addEventListener(
    "fileworks:operation-state",
    updateTrashButton
);

async function initializeRecycleBin() {
    if (!explorerInvoke) return;

    try {
        recycleSupported = await explorerInvoke(
            "recycle_supported"
        );
    } catch {
        recycleSupported = false;
    }

    updateTrashButton();
}

initializeRecycleBin();
