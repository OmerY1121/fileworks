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

trashButton.addEventListener("click", () => {
    updateTrashButton();

    if (trashButton.disabled) return;

    trashSource = activeExplorerPanel.selected.path;

    byId("trash-source").textContent = trashSource;
    trashDialog.showModal();
});

byId("trash-cancel").addEventListener("click", () => {
    trashSource = null;
    trashDialog.close();
});

byId("trash-form").addEventListener("submit", async event => {
    event.preventDefault();

    if (
        !trashSource ||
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
        showOperationMessage(fwText(String(error)), false);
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
