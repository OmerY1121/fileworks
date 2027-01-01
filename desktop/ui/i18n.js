"use strict";

// Apply the preference once per launch. Never reload a window containing pending work.
(() => {
    const preference = "fileworks.legal.locale";
    let locale = navigator.language?.toLowerCase().split("-")[0] === "tr" ? "tr" : "en";
    try {
        const saved = localStorage.getItem(preference);
        if (saved === "en" || saved === "tr") locale = saved;
    } catch { /* Use the system locale if web storage is unavailable. */ }
    document.documentElement.lang = locale;
    globalThis.fileonautLocale = locale;

    function translate(language, key) {
        const tr = globalThis.fileonautTurkish;
        return language === "tr" && Object.hasOwn(tr, key) ? tr[key] : key;
    }
    globalThis.fwText = (key, ...values) => {
        const text = translate(locale, key);
        let index = 0;
        return values.length ? text.replace(/\{\}/g, () => values[index++]) : text;
    };

    // Only application messages go through this formatter. Keep paths and IDs verbatim.
    const prefixes = Object.keys(globalThis.fileonautTurkish).filter(key =>
        !key.includes("{}") && /(: | Operation | Checkpoint )$/.test(key));
    globalThis.fwText.status = message => {
        if (locale !== "tr" || typeof message !== "string") return message;
        return message.split("\n").map(line => {
            const steps = /^(\d+) steps previewed\. (\d+) destination payload bytes\.$/.exec(line);
            if (steps) return fwText("{} steps previewed. {} destination payload bytes.", steps[1], steps[2]);
            const prefix = prefixes.find(key => line.startsWith(key));
            return prefix ? fwText(prefix) + line.slice(prefix.length) : fwText(line);
        }).join("\n");
    };

    // Deferred before any renderers run. Never inspect file data or observe DOM mutations.
    if (locale === "tr") {
        const nodes = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
        while (nodes.nextNode()) {
            const node = nodes.currentNode;
            const key = node.data.trim().replace(/\s+/g, " ");
            const text = translate(locale, key);
            if (text !== key) node.data = node.data.replace(/\S[\s\S]*\S|\S/, () => text);
        }
        for (const attr of ["title", "placeholder", "aria-label", "alt"]) {
            for (const node of document.querySelectorAll("[" + attr + "]")) {
                node.setAttribute(attr, translate(locale, node.getAttribute(attr)));
            }
        }
        const name = document.getElementById("fileflow-name");
        name.defaultValue = translate(locale, name.defaultValue);
    }
    const picker = document.getElementById("app-language");
    const notice = document.getElementById("language-status");
    picker.value = locale;
    globalThis.setFileonautLanguage = next => {
        if (next !== "en" && next !== "tr") return;
        picker.value = next;
        notice.lang = next;
        try {
            localStorage.setItem(preference, next);
            notice.textContent = next === locale ? "" : translate(next,
                "Restart Fileonaut after finishing your work to apply the language everywhere.");
        } catch {
            picker.value = locale;
            notice.textContent = translate(next, "Could not save language.");
        }
    };
})();
