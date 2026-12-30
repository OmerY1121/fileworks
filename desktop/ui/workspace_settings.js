var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";
    const key = "fileworks.storage.preferences.v1";
    const defaults = () => ({ includeHidden: true, excludedDirectoryNames: [] });
    function checkNames(value) {
        if (!value || typeof value.includeHidden !== "boolean" || !Array.isArray(value.excludedDirectoryNames) || value.excludedDirectoryNames.length > 64) throw new Error(fwText("Invalid scan preferences"));
        const names = value.excludedDirectoryNames;
        for (const name of names) {
            if (typeof name !== "string" || !name || name.trim() !== name || name === "." || name === ".." || /[\\/:\p{Cc}]/u.test(name) || new TextEncoder().encode(name).length > 255) throw new Error(fwText("Enter folder names without paths or wildcards (up to 255 UTF-8 bytes each)."));
        }
        return { includeHidden: value.includeHidden, excludedDirectoryNames: [...new Set(names)] };
    }
    function rejectWildcards(value) {
        if (value.excludedDirectoryNames.some(name => /[*?]/.test(name))) {
            throw new Error(fwText("Remove * and ? from the folder names and save again."));
        }
        return value;
    }
    function validate(value) {
        return rejectWildcards(checkNames(value));
    }
    function parseNames(text) {
        if (typeof text !== "string" || text.length > 16384) throw new Error(fwText("Directory exclusion list is too long"));
        return text.split(/\r?\n/).map(name => name.trim()).filter(Boolean);
    }
    function readForEditing(store) {
        const raw = store.getItem(key);
        if (raw === null) return defaults();
        if (raw.length > 32768) throw new Error(fwText("Saved scan preferences are too large; reset them in Settings."));
        return checkNames(JSON.parse(raw));
    }
    function read(store) {
        return rejectWildcards(readForEditing(store));
    }
    function save(store, value) {
        const checked = validate(value);
        store.setItem(key, JSON.stringify(checked));
        return checked;
    }
    function scanPreferences(store) {
        const value = read(store);
        return value.includeHidden && !value.excludedDirectoryNames.length ? null : value;
    }
    function template(kind, version = fwText("Unknown")) {
        const safeVersion = typeof version === "string" && /^v?[0-9]+\.[0-9]+\.[0-9]+(?:[-+][a-zA-Z0-9.-]{1,64})?$/.test(version) ? version : fwText("Unknown");
        if (kind === "bug") return fwText("**Bug report**\nFileWorks version: {}\nOS / version: [fill in]\nSteps to reproduce:\n1. \nExpected behavior:\nActual behavior:\n", (safeVersion));
        if (kind === "feature") return fwText("**Feature request**\nProblem / workflow:\nProposed improvement:\nExpected benefit:\n");
        if (kind === "release") return fwText("**FileWorks release announcement draft**\nVersion: {}\nHighlights:\nKnown limitations:\nVerified release link: [fill in]\n", (safeVersion));
        throw new Error(fwText("Unknown template"));
    }
    globalThis.FileWorksWorkspaceSettings = Object.freeze({ defaults, validate, parseNames, read, save, scanPreferences, template });
    if (typeof document === "undefined") return;
    const root = document.getElementById("fw-workspace-settings");
    if (!root) return;
    const get = id => document.getElementById(id);
    const hidden = get("fw-include-hidden"), names = get("fw-excluded-names"), status = get("fw-settings-status");
    function display(value) { hidden.checked = value.includeHidden; names.value = value.excludedDirectoryNames.join("\n"); }
    function showError(error) { status.textContent = fwText("Preferences not saved or unavailable: {}", (error.message || error)); }
    display(defaults());
    try {
        const saved = readForEditing(localStorage);
        display(saved);
        rejectWildcards(saved);
    } catch (error) { showError(error); }
    get("fw-save-scan-settings").addEventListener("click", () => {
        try { display(save(localStorage, { includeHidden: hidden.checked, excludedDirectoryNames: parseNames(names.value) })); status.textContent = fwText("Saved locally. Applies to the next directory scan; current reports retain their original policy."); }
        catch (error) { showError(error); }
    });
    get("fw-reset-scan-settings").addEventListener("click", () => {
        try { display(save(localStorage, defaults())); status.textContent = fwText("Defaults restored for the next scan."); }
        catch (error) { showError(error); }
    });
    for (const [id, panel] of [["fw-manage-passports", "passport"], ["fw-manage-recovery", "recovery"], ["fw-manage-scan", "disk"]]) {
        get(id).addEventListener("click", () => { selectPage("storage-studio"); globalThis.FileWorksStorageStudio.controller()?.open(panel); });
    }
    const output = get("fw-feedback-template");
    get("fw-generate-template").addEventListener("click", () => {
        output.value = template(get("fw-template-kind").value, get("version")?.textContent?.trim());
        get("fw-feedback-status").textContent = fwText("Draft created locally. Review before sharing.");
    });
    get("fw-copy-template").addEventListener("click", async () => {
        if (!output.value) return;
        try { await navigator.clipboard.writeText(output.value); get("fw-feedback-status").textContent = fwText("Draft copied. Paste it into your chosen community channel."); }
        catch { output.focus(); output.select(); get("fw-feedback-status").textContent = fwText("Clipboard unavailable. Copy the selected text manually."); }
    });
})();
