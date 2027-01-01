"use strict";

const operationDialog = byId("operation-dialog");
const operationButtons =
    document.querySelectorAll("[data-file-operation]");

const operationQueue = [];

let operationRequest = null;
let queueRunning = false;
let queuePaused = false;
let preparingOperation = false;
let jobCounter = 0;

const defaultPolicy = byId("default-copy-policy");
const policySelect = byId("copy-conflict-policy");

const storedPolicy = readPreference(
    "fileworks.copyPolicy", "reject"
);

defaultPolicy.value =
    ["reject", "skip", "rename"].includes(storedPolicy)
        ? storedPolicy : "reject";

defaultPolicy.addEventListener("change", () => {
    savePreference("fileworks.copyPolicy", defaultPolicy.value);
});

function updateCopyPolicy() {
    const overwrite =
        !byId("copy-policy-area").hidden &&
        policySelect.value === "overwrite";

    byId("copy-backup-area").hidden = !overwrite;
    byId("copy-backup-path").required = overwrite;
    byId("copy-backup-path").disabled = !overwrite;

    byId("copy-policy-note").textContent = overwrite
        ? fwText("The original destination will be retained as a backup.")
        : fwText("Existing files will not be replaced.");
}

policySelect.addEventListener("change", updateCopyPolicy);

function updateOperationButtons() {
    const panel = activeExplorerPanel;
    const selected = panel?.selected;

    const enabled = Boolean(
        explorerInvoke &&
        !window.fileonautTrashRunning &&
        !window.fileonautRecoveryRunning &&
        !panel?.busy &&
        selected?.path &&
        ["file", "directory"].includes(selected.kind)
    );

    operationButtons.forEach(button => {
        button.disabled = !enabled && !(panel?.marked.size > 1 && !panel.busy &&
            !window.fileonautTrashRunning && !window.fileonautRecoveryRunning &&
            [...panel.marked].every(item => item.path && ["file","directory"].includes(item.kind)));
    });

    document.dispatchEvent(
        new Event("fileworks:operation-state")
    );
}

function joinedPath(directory, name) {
    const windows = /^[A-Za-z]:\\|^\\\\/.test(directory);
    const separator = windows ? "\\" : "/";

    return directory.endsWith(separator)
        ? directory + name
        : directory + separator + name;
}

function beginFileOperation(action, selected = activeExplorerPanel?.selected) {
    const panel = activeExplorerPanel;

    if (!selected?.path || panel.busy ||
        window.fileonautTrashRunning ||
        window.fileonautRecoveryRunning) return;

    operationRequest = {
        action,
        source: selected.path,
        kind: selected.kind,
        allowPolicy: action === "copy" && selected.kind === "file"
    };

    const title = action[0].toUpperCase() + action.slice(1);
    byId("operation-title").textContent = fwText(title + (selected.kind === "directory" ? " folder" : " file"));
    byId("operation-confirm").textContent = fwText("Queue " + action);

    byId("operation-source").value = selected.path;

    const other = panel === explorerPanels.primary
        ? explorerPanels.secondary
        : explorerPanels.primary;

    const destination = byId("operation-destination");

    const rename = action === "rename";
    operationDialog.classList.toggle("renaming", rename);
    byId("destination-label").textContent = rename ? fwText("New name") : fwText("Destination");
    destination.setCustomValidity("");
    destination.placeholder = rename ? "" : fwText("Choose a folder or enter a full path");
    destination.value = rename
        ? selected.name
        : !other.element.hidden && other.current
            ? joinedPath(other.current, selected.name)
            : "";

    byId("copy-policy-area").hidden =
        !operationRequest.allowPolicy;

    policySelect.value = operationRequest.allowPolicy
        ? defaultPolicy.value : "reject";

    byId("copy-backup-path").value = "";

    updateCopyPolicy();
    operationDialog.showModal();
    copySource=action==="copy"?selected:null;
    refreshCopySpace();
    destination.focus();
    if (rename) {
        const dot = selected.name.lastIndexOf(".");
        destination.setSelectionRange(0, selected.kind === "file" && dot > 0 ? dot : selected.name.length);
    }
}

function showOperationMessage(message, completed) {
    const element = byId("operation-message");

    element.hidden = false;
    element.textContent = message;
    element.dataset.state =
        completed ? "success" : "warning";
}

async function refreshExplorerPanels() {
    for (const panel of Object.values(explorerPanels)) {
        if (panel.current && !panel.busy) {
            await panel.navigate(panel.current, false);
        }
    }
}

// Keep the complete reviewed plan, but render waiting jobs in batches.
const moreJobs=document.createElement("button");
moreJobs.hidden=true;
moreJobs.onclick=()=>revealQueue(true);
byId("queue-list").after(moreJobs);
function revealQueue(expand=false){
    const list=byId("queue-list");
    let available=expand?100:Math.max(0,100-list.childElementCount);
    if(available>0){
        for(const job of operationQueue){
            if(job.element)continue;
            createJobElement(job);
            updateJob(job);
            if(--available===0)break;
        }
    }
    const hidden=Math.max(0,operationQueue.length-list.childElementCount);
    moreJobs.hidden=!hidden;
    moreJobs.textContent=fwText("More results")+" ("+hidden+")";
}

function createJobElement(job) {
    const card = document.createElement("article");
    card.className = "queue-item";

    const header = document.createElement("div");
    header.className = "queue-item-header";

    const title = document.createElement("strong");
    title.textContent = job.archive
        ? job.label
        : fwText(job.action).toLocaleUpperCase(globalThis.fileonautLocale);

    const cancel = document.createElement("button");
    cancel.textContent = fwText("Cancel");

    cancel.addEventListener("click", () => cancelJob(job));

    header.append(title, cancel);

    const paths = document.createElement("div");
    paths.className = "queue-path";
    paths.textContent =
        `${job.source} → ${job.destination}` +
        (job.action === "copy" ? ` · ${fwText(job.policy)}` : "") +
        (job.backup ? fwText(" · Backup: {}", (job.backup)) : "");

    if (job.archive) {
        paths.textContent = job.source;
    }

    const bar = document.createElement("progress");
    bar.className = "queue-progress";
    bar.max = 100;
    bar.value = 0;

    const detail = document.createElement("div");
    detail.className = "queue-detail";
    detail.setAttribute("aria-live", "polite");

    card.append(header, paths, bar, detail);

    if (job.action==="copy" && ["reject","overwrite"].includes(job.policy)) {
        job.resumeButton=document.createElement("button");
        job.resumeButton.type="button";
        job.resumeButton.textContent=fwText("Resume transfer");
        job.resumeButton.onclick=()=>{
            if(job.state!=="incomplete")return;
            retryTransfer(job);
            runQueue();
        };
        card.append(job.resumeButton);
    }
    job.element = card;
    job.cancelButton = cancel;
    job.bar = bar;
    job.detail = detail;

    byId("queue-list").append(card);
}

function retryTransfer(job){
    job.state="queued";
    job.cancelRequested=false;
    job.progress=null;
    job.message=fwText("Waiting for execution");
    updateJob(job);
}

function updateJob(job) {
    if (job.archive) {
        globalThis.FileonautArchiveQueue.update(job);
        return;
    }

    job.element.dataset.state = job.state;

    job.bar.hidden =
        job.action !== "copy" ||
        job.state === "cancelled";

    job.bar.value =
        job.state === "completed" ? 100
            : job.progress?.percentage || 0;

    const running = job.state === "running";

    job.cancelButton.hidden =
        job.state !== "queued" &&
        !(running && job.action === "copy");

    job.cancelButton.disabled = job.cancelRequested;

    job.cancelButton.textContent = job.cancelRequested
        ? fwText("Cancelling...")
        : fwText("Cancel");

    if(job.resumeButton){
        job.resumeButton.hidden=job.state!=="incomplete";
        if(running)job.cancelButton.textContent=job.cancelRequested?fwText("Pausing…"):fwText("Pause transfer");
    }
    if (!running || !job.progress) {
        job.detail.textContent = job.message;
        return;
    }

    const p = job.progress;

    const lines = [
        fwText(p.phase),
        p.current_file,
        fwText("{}% transferred", (p.percentage.toFixed(1))),
        `${formatFileSize(p.transferred_bytes)} / ${formatFileSize(p.total_bytes)}`,
        fwText("Files: {} / {}", (p.completed_files), (p.total_files))
    ];

    if (p.bytes_per_second > 0) {
        lines.push(`${formatFileSize(p.bytes_per_second)}/s`);
    }

    if (p.remaining_seconds !== null) {
        lines.push(
            fwText("Estimated transfer time: {}s", (Math.ceil(p.remaining_seconds)))
        );
    }

    if (job.cancelRequested) {
        lines.push(job.resumeButton ? fwText("Pausing…") : fwText("Cancellation requested"));
    }

    job.detail.textContent =
        lines.filter(Boolean).join("\n");
}

async function cancelJob(job) {
    if (job.archive) {
        return globalThis.FileonautArchiveQueue.cancel(job);
    }

    if (job.state === "queued") {
        job.state = "cancelled";
        job.message = fwText("Cancelled before execution");
        updateJob(job);

        globalThis.FileonautArchiveQueue.pruneFinished(
            operationQueue
        );

        return;
    }

    if (
        job.state !== "running" ||
        job.action !== "copy" ||
        job.cancelRequested
    ) return;

    job.cancelRequested = true;
    updateJob(job);

    try {
        const accepted = await explorerInvoke(
            "cancel_file_operation",
            { jobId: job.id }
        );

        if (!accepted && job.state === "running") {
            job.cancelRequested = false;
            job.message = fwText("Cancellation unavailable");
        }
    } catch {
        job.cancelRequested = false;
        job.message = fwText("Cancellation request failed");
    }

    updateJob(job);
}

async function executeJob(job) {
    if (job.archive) {
        return globalThis.FileonautArchiveQueue.execute(job);
    }

    job.state = "running";
    job.message = job.policy === "overwrite"
        ? fwText("Preparing replacement. Pause takes effect at a safe point.")
        : fwText("Preparing operation...");
    updateJob(job);

    const meter=fwTransfers.track(fwText(job.action==="move"?"Move":job.action==="rename"?"Rename":"Copy"),job.source,"transfers",0);
    let polling = false;

    const timer = setInterval(async () => {
        if (polling || job.state !== "running") return;

        polling = true;

        try {
            const progress = await explorerInvoke(
                "get_operation_progress",
                { jobId: job.id }
            );

            if (progress && job.state === "running") {
                meter.report(progress.session_bytes??progress.transferred_bytes,progress.total_bytes,progress.transferred_bytes);
                job.progress = progress;
                updateJob(job);
            }
        } catch {
            // The operation result remains authoritative.
        } finally {
            polling = false;
        }
    }, 400);

    try {
        const result = await explorerInvoke(
            "execute_file_operation",
            {
                request: {
                    jobId: job.id,
                    ...(job.resumeButton?{resumable:true}:{}),
                    action: job.action,
                    source: job.source,
                    expectedIdentity: job.expectedIdentity,
                    destination: job.destination,
                    policy: job.policy,
                    backup: job.backup
                }
            }
        );

        job.state = result.completed
            ? "completed" : "incomplete";

        job.message = fwText.status(result.message);
    } catch (error) {
        job.state = "incomplete";
        job.message = fwText(String(error));
    } finally {
        clearInterval(timer);
        meter.finish();

        updateJob(job);
        await fwDesk.finished(job);

        showOperationMessage(
            job.message,
            job.state === "completed"
        );
    }
}

const queueAfter=document.createElement("select");
queueAfter.id="queue-after";
queueAfter.setAttribute("aria-label",fwText("After completion"));
queueAfter.add(new Option(fwText("After completion"),""));
queueAfter.add(new Option(fwText("Show destination"),"reveal"));
queueAfter.add(new Option(fwText("Sleep…"),"sleep"));
queueAfter.add(new Option(fwText("Shut down…"),"shutdown"));
byId("pause-queue").after(queueAfter);

function lockedChoice(job) {
    return new Promise(resolve=>{
        const d=document.createElement("dialog");
        const note=document.createElement("p");
        note.textContent=job.source+" — "+job.message;
        d.append(note);
        for(const [value,label] of [["retry",fwText("Retry")],["skip",fwText("Skip")],["all",fwText("Skip all locked items")]]){
            const b=document.createElement("button");
            b.textContent=label;
            b.onclick=()=>d.close(value);
            d.append(b);
        }
        d.onclose=()=>{d.remove();resolve(d.returnValue);};
        document.body.append(d);
        d.showModal();
    });
}

async function runQueue() {
    if (queueRunning || queuePaused) return;

    // Full pane scans are expensive on large destinations. Coalesce small
    // jobs, but always flush the final change, including on pause or error.
    let dirty=false, lastRefresh=performance.now();
    async function flushPanels(){
        if(!dirty)return;
        await refreshExplorerPanels();
        lastRefresh=performance.now();
        dirty=false;
    }
    let skipLocked=false;
    let last=null;
    queueRunning = true;
    updateOperationButtons();

    try {
        while (!queuePaused) {
            const job = operationQueue.find(
                item => item.state === "queued"
            );

            if (!job) {
                if(!dirty)break;
                // A new job can arrive while the final directory read is in flight.
                await flushPanels();
                continue;
            }
            if(!job.element)createJobElement(job);

            // Never persist paths or replay a potentially completed operation on restart.
            savePreference("fileworks.queue.active", "yes");
            if(!job.archive)dirty=true;
            await executeJob(job);
            if(performance.now()-lastRefresh>=2000 || job.state!=="completed" || job.finishFolder)
                await flushPanels();
            last=job;
            if(job.cancelRequested && job.policy==="overwrite" && job.state==="completed"){
                queueAfter.value="";
                job.message=fwText("Replacement completed before pause. The backup was kept.");
                updateJob(job);
                showOperationMessage(job.message,true);
                if(!queuePaused && operationQueue.some(other=>other.state==="queued"))byId("pause-queue").click();
            }
            if(job.state==="incomplete" && job.resumeButton && /file unavailable|os error (32|33)\b|permission denied|access is denied/i.test(job.message)){
                const choice=skipLocked?"skip":await lockedChoice(job);
                if(choice==="retry"){retryTransfer(job);continue;}
                if(choice==="all")skipLocked=true;
            }
            globalThis.fwWorkspace.completion(job.state==="completed");

            if (job.state === "incomplete") {
                byId("review-interruption").hidden = false;
            } else if (byId("review-interruption").hidden) {
                savePreference("fileworks.queue.active", "no");
            }

            globalThis.FileonautArchiveQueue.pruneFinished(
                operationQueue
            );
            if(!moreJobs.hidden)revealQueue();
            if(job.finishFolder && job.state==="completed"){
                if(!queuePaused && operationQueue.some(other=>other.state==="queued"))byId("pause-queue").click();
                globalThis.fwWorkspace.finishMove(job.source,job.destination,job.kind==="file");
                break;
            }
        }
        await flushPanels();
        if(last && !queuePaused && queueAfter.value){
            const action=queueAfter.value;
            queueAfter.value="";
            if(last.state==="completed" && !last.finishFolder &&
                operationQueue.every(item=>item.state==="completed") &&
                (action!=="reveal" || last.destination)){
                await explorerInvoke("workspace_action",{action,path:action==="reveal"?last.destination:"",name:""})
                    .catch(error=>showOperationMessage(String(error),false));
            }
        }
    } finally {
        try { await flushPanels(); }
        finally {
            queueRunning = false;
            updateOperationButtons();
        }
    }
}

async function submitFileOperation(event) {
    event.preventDefault();

    if (preparingOperation || !operationRequest || !explorerInvoke ||
        window.fileonautTrashRunning ||
        window.fileonautRecoveryRunning) return;

    const field = byId("operation-destination");
    const submittedValue = field.value;
    let destination = submittedValue;
    if (!destination.trim()) return;
    if (operationRequest.action === "rename") {
        if (/[\\/:]/.test(destination) || ["..", "."].includes(destination.trim())) {
            field.setCustomValidity(fwText("Enter a name without a folder path."));
            field.reportValidity();
            return;
        }
        const source = operationRequest.source;
        const separator = Math.max(source.lastIndexOf("/"), source.lastIndexOf("\\"));
        destination = source.slice(0, separator + 1) + destination;
    }

    const policy = operationRequest.allowPolicy
        ? policySelect.value : "reject";

    const backup = policy === "overwrite"
        ? byId("copy-backup-path").value : null;

    if (policy === "overwrite" && !backup.trim()) return;

    const request = operationRequest;
    const stillConfirmed = () =>
        operationRequest === request && operationDialog.open &&
        field.value === submittedValue &&
        (!request.allowPolicy || policySelect.value === policy) &&
        (backup === null || byId("copy-backup-path").value === backup);
    let expectedIdentity;

    preparingOperation = true;
    byId("operation-confirm").disabled = true;

    try {
        expectedIdentity = await explorerInvoke(
            "capture_source_identity",
            { source: request.source }
        );
    } catch (error) {
        if (stillConfirmed()) {
            operationDialog.close();
            showOperationMessage(fwText(String(error)), false);
        }
        return;
    } finally {
        preparingOperation = false;
        byId("operation-confirm").disabled = false;
    }

    if (!stillConfirmed() ||
        window.fileonautTrashRunning ||
        window.fileonautRecoveryRunning) return;

    const finishFolder=globalThis.fwWorkspace.crossVolume(request.action,{kind:request.kind,path:request.source},destination);
    const job = {
        ...request,
        finishFolder,
        action:finishFolder?"copy":request.action,
        expectedIdentity,
        destination,
        policy,
        backup,
        id: `job-${Date.now()}-${++jobCounter}`,
        state: "queued",
        message: fwText("Waiting for execution"),
        progress: null,
        cancelRequested: false
    };

    operationQueue.push(job);

    createJobElement(job);
    updateJob(job);

    byId("queue-empty").hidden = true;

    operationRequest = null;
    operationDialog.close();

    showOperationMessage(fwText("Operation added to queue."), true);

    runQueue();
}

operationButtons.forEach(button => {
    button.addEventListener("click", () => {
        if (activeExplorerPanel?.marked.size > 1) {
            globalThis.fwWorkspace.batch(activeExplorerPanel, button.dataset.fileOperation);
        } else beginFileOperation(button.dataset.fileOperation);
    });
});

let copySource=null;
function refreshCopySpace(){
    const destination=byId("operation-destination").value;
    fwDesk.copyPreview(byId("copy-space"),destination,copySource?[copySource]:[]);
}
byId("operation-destination").addEventListener("input", event => {
    event.target.setCustomValidity("");
    refreshCopySpace();
});

byId("operation-form").addEventListener(
    "submit", submitFileOperation
);

byId("operation-cancel").addEventListener("click", () => {
    operationRequest = null;
    operationDialog.close();
});

operationDialog.addEventListener("close", () => {
    copySource=null;
    fwDesk.copyPreview(byId("copy-space"));
    operationRequest = null;
});

byId("clear-queue").addEventListener("click", () => {
    for (let i = operationQueue.length - 1; i >= 0; i--) {
        const job = operationQueue[i];

        if (["queued", "running"].includes(job.state)) {
            continue;
        }

        job.element.remove();
        operationQueue.splice(i, 1);
    }

    revealQueue();
    byId("queue-empty").hidden =
        operationQueue.length !== 0;
});

document.addEventListener(
    "fileworks:selection",
    updateOperationButtons
);

updateOperationButtons();

byId("pause-queue").addEventListener("click", () => {
    const note = byId("queue-note");
    if (queuePaused && (window.fileonautRecoveryRunning || window.fileonautTrashRunning)) {
        note.textContent = fwText("Finish recovery or recycling before resuming.");
        return;
    }
    queuePaused = !queuePaused;
    byId("pause-queue").setAttribute("aria-pressed", String(queuePaused));
    byId("pause-queue").textContent = queuePaused ? fwText("Resume queue") : fwText("Pause queue");
    note.textContent = queuePaused
        ? fwText("Paused between jobs. The current operation can finish. Waiting jobs are local to this session.")
        : fwText("Queue resumed.");
    if (!queuePaused) runQueue();
});

byId("queue-report").addEventListener("click", () => {
    const counts = { queued: 0, running: 0, completed: 0, cancelled: 0, incomplete: 0, other: 0 };
    for (const job of operationQueue) {
        const state = typeof job.state === "string" && Object.hasOwn(counts, job.state) ? job.state : "other";
        counts[state]++;
    }
    const version = byId("version").textContent;
    const text = JSON.stringify({
        version: /^v[0-9]+\.[0-9]+\.[0-9]+$/.test(version) ? version : "unknown",
        backend: Boolean(explorerInvoke),
        paused: queuePaused,
        reviewSuggested: !byId("review-interruption").hidden,
        queue: counts
    }, null, 2);
    byId("queue-summary").value = text;
    const link = byId("queue-download");
    if (link.hasAttribute("href")) URL.revokeObjectURL(link.href);
    link.href = URL.createObjectURL(new Blob([text], { type: "text/plain;charset=utf-8" }));
    byId("queue-diagnostics").hidden = false;
});
