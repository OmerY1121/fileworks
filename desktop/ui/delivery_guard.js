"use strict";

const signedUpdatesAvailable = globalThis.__TAURI__?.core?.invoke
    ? globalThis.__TAURI__.core.invoke("signed_update_available").catch(() => false)
    : Promise.resolve(false);

document.addEventListener("DOMContentLoaded", () => {
    const get = id => document.getElementById(id);
    if (!globalThis.__TAURI__?.core?.invoke || !get("delivery-guard-view")) return;
    const invoke = (...args) => globalThis.__TAURI__.core.invoke(...args);

    let plan;
    let explorer;
    let busy = false;
    let request = 0;
    const status = get("delivery-status");
    const coverage = get("delivery-coverage");
    const findings = get("delivery-findings");
    const preview = get("delivery-preview");
    const publish = get("delivery-publish");

    function list(container, items) {
        container.replaceChildren(...items.map(text => {
            const li = document.createElement("li");
            li.textContent = text;
            return li;
        }));
        return container;
    }

    function refresh() {
        publish.disabled = busy || !plan ||
            (plan.sender?.findings && !findings.checked) ||
            (plan.sender?.unscanned?.length > 0 && !coverage.checked);
    }

    async function work(action) {
        if (busy) return;
        busy = true;
        refresh();
        status.textContent = fwText("Working…");
        try {
            await action();
        } catch (error) {
            status.textContent = fwText(String(error));
        } finally {
            busy = false;
            refresh();
        }
    }

    function showReview(next) {
        plan = next;
        preview.hidden = false;
        get("delivery-output").textContent = fwText("Output: {}", (plan.output));
        const selected = plan.sender?.files ?? [];
        const unscanned = new Set(plan.sender?.unscanned ?? []);
        const byOutput = new Map(selected.map(file => [file.output, file]));
        list(get("delivery-files"), plan.receipt.files.map(file => {
            const matches = (byOutput.get(file.path)?.findings ?? []).map(finding =>
                finding.dependency ? `${fwText(finding.kind)}: ${finding.dependency}` : fwText(finding.kind));
            if (unscanned.has(file.path)) matches.push(fwText("Incomplete scan coverage"));
            return fwText("{} ({} bytes){}", (file.path), (file.bytes), (matches.length ? ` — ${matches.join(", ")}` : ""));
        }));
        const excluded = plan.sender?.exclusions ?? [];
        get("delivery-exclusions").hidden = !excluded.length;
        get("delivery-exclusions").textContent = excluded.length ? fwText("Excluded: {}", (excluded.join(", "))) : "";
        const changes = plan.changes ?? [];
        list(get("delivery-changes"), changes.map(change =>
            fwText("{}: {} ({} → {} bytes)", fwText(change.kind), (change.path), (change.previous_bytes ?? "—"), (change.target_bytes ?? "—"))));
        get("delivery-changes").hidden = !changes.length;
        findings.checked = false;
        coverage.checked = false;
        get("delivery-findings-label").hidden = !plan.sender?.findings;
        get("delivery-coverage-label").hidden = !unscanned.size;
        status.textContent = fwText("Review the files and output before approving.");
    }

    for (const mode of ["full", "delta", "apply"]) {
        get(`delivery-${mode}`).addEventListener("click", () => work(async () => {
            const current = ++request;
            plan = undefined;
            preview.hidden = true;
            const next = await invoke("delivery_prepare", { mode, useExplorer: Boolean(explorer) && mode !== "apply" });
            if (current !== request) return;
            explorer = undefined;
            get("delivery-explorer").hidden = true;
            showReview(next);
        }));
    }

    findings.addEventListener("change", refresh);
    coverage.addEventListener("change", refresh);
    publish.addEventListener("click", () => {
        if (publish.disabled) return;
        work(async () => {
            const id = plan.id;
            plan = undefined;
            preview.hidden = true;
            const output = await invoke("delivery_publish", {
                id,
                acknowledgement: { findings: findings.checked, incomplete_scan: coverage.checked }
            });
            status.textContent = fwText("Created {}. Receipt ID: {}.", (output.path), (output.receipt_id));
            if (output.journal_error) {
                get("delivery-recovery-id").value = output.operation_id;
                status.textContent += fwText(" Journal needs recovery: {}.", (output.operation_id));
            }
        });
    });

    get("delivery-cancel").addEventListener("click", async () => {
        request += 1;
        plan = undefined;
        preview.hidden = true;
        refresh();
        try {
            await invoke("delivery_cancel");
            status.textContent = fwText("Cancellation requested.");
        } catch (error) {
            status.textContent = fwText(String(error));
        }
    });

    get("delivery-verify").addEventListener("click", () => work(async () => {
        const container = get("delivery-recipient");
        container.replaceChildren();
        const input = id => get(id).value.trim() || null;
        const response = await invoke("delivery_verify", {
            expected: input("delivery-expected"),
            senderKey: input("delivery-sender-key"),
            signature: input("delivery-signature")
        });
        const view = response.view;
        const entries = new Map(view.discrepancies.map(item => [item.path, item.issue]));
        const summary = document.createElement("p");
        summary.textContent = fwText("{}. Receipt ID: {}.", (entries.size ? fwText("Delivery has discrepancies") : fwText("Contents verified")), (view.receipt_id)) +
            (response.sender_signature_verified ? fwText(" Sender signature verified.") : "");
        container.append(summary, list(document.createElement("ul"), [
            ...view.receipt.files.map(file => fwText("{} ({} bytes) — {}", (file.path), (file.bytes), fwText(entries.get(file.path) ?? "verified"))),
            ...view.discrepancies.filter(file => file.issue === "unexpected").map(file => fwText("{} — unexpected", (file.path)))
        ]));
        status.textContent = fwText("Verification finished.");
    }));

    get("delivery-find-recovery").addEventListener("click", () => work(async () => {
        const pending = await invoke("delivery_pending_recovery");
        list(get("delivery-recovery-list"), pending.map(item => `${item.id} — ${item.path ?? ""}`));
        if (pending.length === 1) get("delivery-recovery-id").value = pending[0].id;
        status.textContent = pending.length ? fwText("Choose the operation to reconcile.") : fwText("No interrupted exports.");
    }));

    get("delivery-recover").addEventListener("click", () => work(async () => {
        const id = get("delivery-recovery-id").value.trim();
        const recovered = await invoke("delivery_recover", { id });
        status.textContent = recovered ?
            fwText("Recovered {}. Receipt ID: {}.", (recovered.path), (recovered.receipt_id)) :
            fwText("The expected ZIP is missing. This operation remains unresolved.");
    }));

    invoke("delivery_startup").then(location => {
        if (!location) return;
        explorer = location;
        get("delivery-explorer").textContent = location.selected_name ?? location.directory;
        get("delivery-explorer").hidden = false;
        openWorkspacePage("delivery-guard");
    }).catch(error => { status.textContent = fwText(String(error)); });

    const updateStatus = get("signed-update-status");
    const updateReview = get("signed-update-review");
    const updateInstall = get("signed-update-install");
    const channel = get("update-channel");
    const auto = get("update-auto");
    const check = get("update-check");
    const download = get("update-download");
    const later = get("update-later");
    const notes = get("update-notes");
    const notice = get("update-notice");
    const progress = get("update-progress");
    const prefix = "fileworks.update.";
    let candidate, update, working = false;
    channel.value = readPreference(prefix + "channel", "stable") === "beta" ? "beta" : "stable";
    auto.checked = readPreference(prefix + "auto", "true") === "true";
    const channelHint = get("update-channel-hint");
    channelHint.hidden = channel.value !== "beta";

    function resetUpdate() {
        candidate = update = undefined;
        updateInstall.disabled = true;
        notice.hidden = download.hidden = later.hidden = true;
        notes.textContent = updateStatus.textContent = "";
    }

    async function runUpdate(action) {
        if (working) return;
        working = true;
        for (const control of [check, channel, download, later, updateReview, updateInstall]) {
            control.disabled = true;
        }
        try {
            await action();
        } catch (error) {
            updateStatus.textContent = fwText(String(error));
        } finally {
            progress.hidden = true;
            working = false;
            for (const control of [check, channel, download, later, updateReview]) control.disabled = false;
            updateInstall.disabled = !update;
        }
    }

    function checkNow(background = false) {
        return runUpdate(async () => {
            resetUpdate();
            updateStatus.textContent = fwText("Checking GitHub Releases…");
            try {
                candidate = await invoke("signed_update_check", { channel: channel.value });
            } catch (error) {
                if (!background) throw error;
                updateStatus.textContent = fwText("Could not check for updates. Try again later.");
                return;
            }
            if (!candidate) {
                updateStatus.textContent = fwText("No newer signed release found.");
                return;
            }
            const { version, bytes } = candidate.manifest;
            updateStatus.textContent = "Fileonaut " + version + fwText(" available (") + Math.ceil(bytes / 1024) + " KiB).";
            notes.textContent = candidate.notes;
            notice.textContent = fwText("Update to ") + version;
            download.hidden = later.hidden = notice.hidden = false;
        });
    }

    function reviewed(result) {
        resetUpdate();
        update = result;
        updateStatus.textContent = fwText("Verified Fileonaut ") + result.manifest.version + " (" + fwText(result.manifest.channel) + ").";
        later.hidden = false;
    }

    const panel = get("signed-update-panel");
    signedUpdatesAvailable.then(enabled => { panel.hidden = !enabled; });

    async function checkAtStartup() {
        if (!(await signedUpdatesAvailable)) return;
        const attempt = readPreference(prefix + "attempt", "");
        if (attempt) {
            const version = await invoke("app_version");
            savePreference(prefix + "attempt", "");
            if (version === attempt) {
                updateStatus.textContent = fwText("The last installation did not change this version. Retry or choose signed files.");
                notice.textContent = fwText("Review last update");
                notice.hidden = false;
                return;
            }
        }
        if (auto.checked && Date.now() >= Number(readPreference(prefix + "later", "0"))) await checkNow(true);
    }

    const start = () => checkAtStartup().catch(() => {});
    if (window.__TAURI_INTERNALS__) {
        document.addEventListener("fileworks:terms-ready", start, { once: true });
    } else {
        start();
    }
    notice.addEventListener("click", () => {
        openWorkspacePage("settings");
        panel.scrollIntoView({ block: "center" });
        (download.hidden ? check : download).focus({ preventScroll: true });
    });
    auto.addEventListener("change", () => savePreference(prefix + "auto", String(auto.checked)));
    channel.addEventListener("change", () => {
        channelHint.hidden = channel.value !== "beta";
        savePreference(prefix + "channel", channel.value);
        resetUpdate();
    });
    check.addEventListener("click", () => checkNow());
    later.addEventListener("click", () => {
        savePreference(prefix + "later", String(Date.now() + 86400000));
        resetUpdate();
        updateStatus.textContent = fwText("Startup checks paused for 24 hours.");
    });
    download.addEventListener("click", () => runUpdate(async () => {
        if (!candidate) return;
        const { version, sha256, bytes } = candidate.manifest;
        progress.value = 0;
        progress.max = bytes;
        progress.hidden = false;
        updateStatus.textContent = fwText("Downloading and verifying…");
        const reporter = new globalThis.__TAURI__.core.Channel();
        const meter=fwTransfers.track(fwText("Download"),"Fileonaut "+version,"transfers",bytes);
        reporter.onmessage = count => { progress.value = count; meter.report(count); };
        try {
            reviewed(await invoke("signed_update_download", {
                version, sha256, channel: channel.value, progress: reporter
            }));
        } finally { meter.finish(); }
    }));
    updateReview.addEventListener("click", () => runUpdate(async () => {
        resetUpdate();
        reviewed(await invoke("signed_update_review"));
    }));
    updateInstall.addEventListener("click", () => runUpdate(async () => {
        if (!update) return;
        const id = update.id;
        resetUpdate();
        savePreference(prefix + "attempt", await invoke("app_version"));
        try {
            await invoke("signed_update_install", { id });
        } catch (error) {
            savePreference(prefix + "attempt", "");
            throw error;
        }
    }));
});
