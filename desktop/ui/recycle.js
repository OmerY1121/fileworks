"use strict";

const trashButton = byId("trash-button");
const trashDialog = byId("trash-dialog");

let recycleSupported = false;
let trashSource = null;

window.fileworksTrashRunning = false;

function updateTrashButton() {
    const selected = activeExplorerPanel?.selected;

    trashButton.disabled = !(
        recycleSupported &&
        !queueRunning &&
        !recoveryRunning &&
        !window.fileworksTrashRunning &&
        !activeExplorerPanel?.busy &&
        selected?.path &&
        selected.kind === "file"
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

    trashSource = activeExplorerPanel.selected.path;

    byId("trash-source").textContent = trashSource;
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
        activeExplorerPanel?.selected?.path !== trashSource ||
        !recycleSupported ||
        queueRunning ||
        recoveryRunning ||
        window.fileworksTrashRunning
    ) return;

    const source = trashSource;

    window.fileworksTrashRunning = true;

    trashDialog.close();
    trashSource = null;

    updateOperationButtons();
    updateTrashButton();

    showOperationMessage(
        fwText("Waiting for Windows Recycle Bin..."),
        false
    );

    try {
        const message = await explorerInvoke(
            "recycle_file",
            { source }
        );

        showOperationMessage(fwText.status(message), true);
    } catch (error) {
        showOperationMessage(fwText.status(String(error)), false);
    } finally {
        await refreshExplorerPanels();

        window.fileworksTrashRunning = false;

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
