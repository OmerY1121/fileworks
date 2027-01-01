"use strict";

const modules = [
    ["home", fwText("Home"), "home", fwText("Your Fileonaut workspace.")],
    ["explorer", fwText("Files"), "folder", fwText("Open two folders side by side.")],
    ["compare", fwText("Compare"), "compare", fwText("Check if two files match.")],
    ["compare-studio", fwText("Compare and merge"), "columns", fwText("Review differences and sync folders.")],
    ["duplicates", fwText("Duplicates"), "duplicates", fwText("Find files with the same content.")],
    ["hash", fwText("File checksums"), "hash", fwText("Calculate and verify file hashes.")],
    ["archive-studio", fwText("Archives"), "archive", fwText("Create, extract or check an archive.")],
    ["storage-studio", fwText("Disk tools"), "storage", fwText("See what’s taking up space.")],
    ["fileflow", fwText("Automation"), "flow", fwText("Set up rules for recurring tasks.")],
    ["delivery-guard", fwText("Delivery packages"), "parcel", fwText("Check or update a package.")],
    ["queue", fwText("Queue"), "queue", fwText("See running and pending jobs.")],
    ["history", fwText("History"), "history", fwText("View past operations.")],
    ["recovery", fwText("Recovery"), "recovery", fwText("Check which operations you can undo.")],
    ["settings", fwText("Settings"), "settings", fwText("Language, theme and preferences")]
];

// Keep all tools reachable without mode switches or extra backend requests.
const navigationGroups = [
    [fwText("Tools"), ["home", "explorer", "archive-studio", "storage-studio", "compare", "duplicates", "hash"]],
    [fwText("Advanced"), ["compare-studio", "fileflow", "delivery-guard"]],
    [fwText("Management"), ["queue", "history", "recovery", "settings"]]
];

const byId = id => document.getElementById(id);

function renderIcons() {
    document.querySelectorAll("[data-icon]").forEach(element => {
        element.innerHTML = icon(element.dataset.icon);
    });
}

function installDockMagnification() {
    const dock = document.querySelector("#explorer-view .toolbar.actions");
    const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
    const axis = () => ({value: 0, velocity: 0});
    const items = Array.from(dock.querySelectorAll("button"), button => ({
        button, icon: button.querySelector("[data-icon]"), grow: axis(), slide: axis()
    }));
    const enabled = byId("dock-enabled");
    const strength = byId("dock-strength");
    const speed = byId("dock-speed");
    enabled.checked = readPreference("fw.dock.enabled", "on") !== "off";
    strength.value = readPreference("fw.dock.strength", "65");
    speed.value = readPreference("fw.dock.speed", "100");
    function syncDock(save = false) {
        reset();
        byId("dock-reduced").hidden = !reducedMotion.matches;
        dock.classList.toggle("motion-off", !enabled.checked || reducedMotion.matches);
        strength.disabled = speed.disabled = !enabled.checked || reducedMotion.matches;
        byId("dock-strength-value").value = (strength.valueAsNumber/100).toLocaleString(fileonautLocale,{style:"percent",signDisplay:"always"});
        byId("dock-speed-value").value = (speed.valueAsNumber / 100).toLocaleString(fileonautLocale) + "×";
        if (save) {
            savePreference("fw.dock.enabled", enabled.checked ? "on" : "off");
            savePreference("fw.dock.strength", strength.value);
            savePreference("fw.dock.speed", speed.value);
        }
    }
    for (const control of [enabled, strength, speed]) control.addEventListener("input", () => syncDock(true));
    byId("dock-defaults").onclick = () => {
        enabled.checked = true;
        strength.value = "65";
        speed.value = "100";
        syncDock(true);
    };
    let frame = 0, lastTime = 0, pointerX = null, radius = 0;

    // Read the fixed slots once per visit, never the moving artwork's bounds.
    function measure() {
        const bottom = byId("panels").getBoundingClientRect().bottom;
        const slots = items.map(item => item.button.getBoundingClientRect());
        const pitch = (slots.at(-1).right - slots[0].left) / slots.length;
        if (!pitch) return false;
        radius = pitch * 1.85;
        items.forEach((item, index) => {
            const {icon} = item;
            const slot = slots[index];
            const room = slot.top + icon.offsetTop + icon.offsetHeight - bottom - 4;
            const peak = Math.min(1 + strength.valueAsNumber / 100, room / icon.offsetHeight, slot.width * .94 / icon.offsetWidth);
            item.center = slot.left + slot.width / 2;
            item.growth = Math.max(0, peak - 1);
            item.spread = Math.max(0, Math.min(pitch * .115 * strength.valueAsNumber / 65, (slot.width - icon.offsetWidth * peak) / 2));
        });
        return true;
    }

    // Exact critically damped spring step. Keep velocity across pointer reversals.
    function advance(axis, target, dt, rate, decay, epsilon) {
        const gap = axis.value - target;
        const drift = (axis.velocity + rate * gap) * dt;
        axis.value = target + (gap + drift) * decay;
        axis.velocity = (axis.velocity - rate * drift) * decay;
        if (Math.abs(axis.value - target) > epsilon || Math.abs(axis.velocity) > rate * epsilon) return true;
        axis.value = target;
        axis.velocity = 0;
        return false;
    }

    function schedule() {
        if (!frame) frame = requestAnimationFrame(paint);
    }
    function paint(time) {
        frame = 0;
        if (!radius && !measure()) return reset();
        const dt = lastTime ? Math.min(.05, (time - lastTime) / 1000) : 1 / 120;
        lastTime = time;
        const rate = (pointerX === null ? 36 : 68) * speed.valueAsNumber / 100;
        const decay = Math.exp(-rate * dt);
        let moving = false;
        for (const item of items) {
            const distance = pointerX === null ? 1 : (item.center - pointerX) / radius;
            const phase = distance * Math.PI;
            const weight = Math.abs(distance) < 1 ? (1 + Math.cos(phase)) / 2 : 0;
            const shift = weight ? item.spread * Math.sin(phase) * Math.sqrt(weight) : 0;
            const growing = advance(item.grow, item.growth * weight, dt, rate, decay, .0003);
            const sliding = advance(item.slide, shift, dt, rate, decay, .025);
            moving ||= growing || sliding;
            const next = item.grow.value || item.slide.value
                ? `translateX(${item.slide.value}px) scale(${1 + item.grow.value})` : "";
            if(item.lastTransform!==next){
                item.icon.style.transform=next;
                item.lastTransform=next;
            }
        }
        if (moving) schedule();
        else {
            lastTime = 0;
            if (pointerX === null) reset();
        }
    }

    function reset() {
        cancelAnimationFrame(frame);
        frame = lastTime = radius = 0;
        pointerX = null;
        for (const item of items) {
            const {icon,grow,slide}=item;
            item.lastTransform="";
            grow.value = grow.velocity = slide.value = slide.velocity = 0;
            icon.style.removeProperty("transform");
        }
        dock.classList.remove("magnifying");
    }
    function track(event) {
        if (!enabled.checked || event.pointerType === "touch" || reducedMotion.matches || pointerX === event.clientX) return;
        if (pointerX === null) dock.classList.add("magnifying");
        pointerX = event.clientX;
        schedule();
    }
    dock.addEventListener("pointerenter", track);
    dock.addEventListener("pointermove", track);
    dock.addEventListener("pointerleave", () => {
        if (pointerX === null) return;
        pointerX = null;
        schedule();
    });
    dock.addEventListener("pointercancel", reset);
    dock.addEventListener("keydown", reset);
    window.addEventListener("blur", reset);
    document.addEventListener("visibilitychange",()=>{if(document.hidden)reset();});
    reducedMotion.addEventListener("change", () => syncDock());
    syncDock();
    const layout = new ResizeObserver(() => {
        radius = 0;
        if (pointerX !== null) schedule();
    });
    layout.observe(dock);
    layout.observe(byId("panels"));
    for (const {button} of items) layout.observe(button);
}

function readPreference(key, fallback) {
    try {
        return localStorage.getItem(key) || fallback;
    } catch {
        return fallback;
    }
}

function savePreference(key, value) {
    try {
        localStorage.setItem(key, value);
    } catch {
        // Preferences remain available for this session.
    }
}

let activePage = "explorer";

function selectPage(id) {
    const module = modules.find(item => item[0] === id);

    if (!module) return;

    const previousPage = activePage;
    activePage = id;
    if (id === "home") {
        arrangeDashboard();
    } else if (id !== previousPage) {
        recentTools = [id, ...recentTools.filter(tool => tool !== id)].slice(0, 4);
    }
    if (id === "history" && typeof loadHistory === "function") loadHistory();

    byId("page-title").textContent = module[1];
    byId("page-icon").innerHTML = icon(module[2]);
    byId("explorer-view").hidden = id !== "explorer";
    byId("settings-view").hidden = id !== "settings";

    const toolPages = ["hash", "compare", "compare-studio", "duplicates", "archive-studio", "storage-studio", "fileflow", "delivery-guard", "queue", "history", "recovery"];

    for (const page of toolPages) {
        byId(`${page}-view`).hidden = page !== id;
    }

    // Stop hidden Storage panel rendering; backend sessions and cancellation state remain alive.
    const storage = globalThis.FileonautStorageStudio?.controller();
    if (previousPage === "storage-studio" && id !== "storage-studio") storage?.suspend();
    if (id === "storage-studio" && previousPage !== id) storage?.resume();

    byId("module-view").hidden =
        id === "explorer" ||
        id === "settings" ||
        toolPages.includes(id);


    byId("workspace-status").textContent =
        id === "explorer"
            ? fwText("No directory selected")
            : id === "settings"
                ? fwText("Workspace preferences")
                : toolPages.includes(id)
                    ? module[1]
                    : fwText("Workspace overview");
    if (id === "history") document.dispatchEvent(new Event("fileworks:history-visible"));
    if (id === "explorer") document.dispatchEvent(new Event("fileworks:explorer-visible"));

    document.querySelectorAll(".nav-button").forEach(button => {
        const active = button.dataset.page === activePage;

        button.classList.toggle("active", active);

        if (active) {
            button.setAttribute("aria-current", "page");
        } else {
            button.removeAttribute("aria-current");
        }
    });
}

function openWorkspacePage(id) {
    selectPage(id);
    byId("page-title").focus();
}

function buildNavigation() {
    const fragment = document.createDocumentFragment();
    for (const [groupName, ids] of navigationGroups) {
        const group = document.createElement("div");
        group.className = "nav-group";
        group.setAttribute("role", "group");
        group.setAttribute("aria-label", groupName);
        const advanced = ids.includes("fileflow");
        const heading = document.createElement(advanced ? "button" : "div");
        heading.className = "nav-group-heading";
        heading.textContent = groupName;
        if (advanced) {
            const toggle = collapsed => {
                group.classList.toggle("folded", collapsed);
                heading.setAttribute("aria-expanded", String(!collapsed));
            };
            toggle(readPreference("fw.tools.folded", "no") === "yes");
            heading.addEventListener("click", () => {
                const folded = !group.classList.contains("folded");
                toggle(folded);
                savePreference("fw.tools.folded", folded ? "yes" : "no");
            });
        } else heading.setAttribute("aria-hidden", "true");
        group.append(heading);
        for (const id of ids) {
            const [, title, symbol] = modules.find(item => item[0] === id);
            const button = document.createElement("button");
            const label = document.createElement("span");
            button.type = "button";
            button.className = "nav-button";
            button.dataset.page = id;
            button.title = title;
            button.setAttribute("aria-label", title);
            button.innerHTML = icon(symbol);
            label.textContent = title;
            button.append(label);
            button.addEventListener("click", () => openWorkspacePage(id));
            group.append(button);
            if (id === "fileflow") {
                const lock=document.createElement("button");
                lock.type="button";
                lock.className="nav-button";
                lock.title=fwText("File lock");
                lock.setAttribute("aria-label",lock.title);
                lock.innerHTML=icon("lock");
                const caption=document.createElement("span");
                caption.textContent=lock.title;
                lock.append(caption);
                lock.addEventListener("click",()=>globalThis.fwWorkspace.fileUsers());
                group.append(lock);
            }
        }
        fragment.append(group);
    }
    byId("navigation").replaceChildren(fragment);
}

// Create the dashboard once; filter its small fixed catalogue without rebuilding DOM.
const dashboardSections = [];
const dashboardCards = [];
const favorites = new Set(readPreference("fileworks.favorites", "").split(",")
    .filter(id => modules.some(([tool]) => id === tool && id !== "home")));
let recentTools = [];

function arrangeDashboard() {
    const [pinned, recent] = dashboardSections;
    const recentRows = [];
    for (const card of dashboardCards) {
        const { id, pin, title, row, group } = card;
        const saved = favorites.has(id);
        pin.setAttribute("aria-pressed", String(saved));
        pin.title = saved ? fwText("Remove {} from favorites", title) : fwText("Add {} to favorites", title);
        pin.textContent = saved ? "★" : "☆";
        const position = recentTools.indexOf(id);
        if (saved) pinned.grid.append(row);
        else if (position >= 0) recentRows[position] = row;
        else group.grid.append(row);
    }
    recent.grid.append(...recentRows.filter(Boolean));
    filterDashboard();
}

function filterDashboard() {
    const query = byId("dashboard-search").value.trim().toLocaleLowerCase(globalThis.fileonautLocale);
    let visible = 0;
    for (const { row, search } of dashboardCards) {
        row.hidden = !search.includes(query);
        if (!row.hidden) visible++;
    }
    for (const { section, grid } of dashboardSections) {
        section.hidden = !grid.querySelector(".dashboard-row:not([hidden])");
    }
    byId("dashboard-status").textContent = visible === 0
        ? fwText("No tools found.")
        : fwText(visible === 1 ? "{} tool" : "{} tools", visible);
    byId("dashboard-clear").disabled = byId("dashboard-search").value.length === 0;
}

function buildDashboard() {
    const fragment = document.createDocumentFragment();
    for (const [name, ids] of [[fwText("Favorites"), []], [fwText("Recently used"), []], ...navigationGroups]) {
        const section = document.createElement("section");
        section.className = "dashboard-group";
        section.setAttribute("aria-label", name);
        const heading = document.createElement("h2");
        heading.textContent = name;
        const grid = document.createElement("div");
        grid.className = "dashboard-grid";
        const group = { section, grid };
        for (const id of ids.filter(id => id !== "home")) {
            const [, title, symbol, description] = modules.find(item => item[0] === id);
            const button = document.createElement("button");
            button.type = "button";
            button.className = "dashboard-tool";
            button.dataset.dashboardPage = id;
            button.setAttribute("aria-label", fwText("Open {}", (title)));
            const glyph = document.createElement("span");
            glyph.className = "dashboard-glyph";
            glyph.innerHTML = icon(symbol);
            const copy = document.createElement("span");
            const label = document.createElement("strong");
            label.textContent = title;
            const detail = document.createElement("small");
            detail.textContent = description;
            copy.append(label, detail);
            button.append(glyph, copy);
            button.addEventListener("click", () => openWorkspacePage(id));
            const row = document.createElement("div");
            row.className = "dashboard-row";
            const pin = document.createElement("button");
            pin.type = "button";
            pin.className = "dashboard-pin";
            pin.setAttribute("aria-label", fwText("Favorite: {}", title));
            pin.addEventListener("click", () => {
                if (favorites.has(id)) favorites.delete(id);
                else favorites.add(id);
                savePreference("fileworks.favorites", [...favorites].join(","));
                arrangeDashboard();
                pin.focus();
            });
            row.append(button, pin);
            const search = `${title} ${description} ${name}`.toLocaleLowerCase(globalThis.fileonautLocale);
            dashboardCards.push({ id, row, title, pin, group, search });
        }
        section.append(heading, grid);
        dashboardSections.push(group);
        fragment.append(section);
    }
    byId("dashboard-groups").replaceChildren(fragment);
    const search = byId("dashboard-search");
    const clear = () => {
        search.value = "";
        filterDashboard();
        search.focus();
    };
    search.addEventListener("input", filterDashboard);
    search.addEventListener("keydown", event => {
        if (event.key === "Escape" && search.value) {
            event.preventDefault();
            clear();
        }
    });
    byId("dashboard-clear").addEventListener("click", clear);
    arrangeDashboard();
}

let theme = readPreference("fileworks.theme", "system");

function applyTheme(value) {
    if (!["system", "light", "dark"].includes(value)) {
        value = "system";
    }

    theme = value;
    document.documentElement.dataset.theme = theme;
    savePreference("fileworks.theme", theme);

    document.querySelectorAll("[data-theme-choice]")
        .forEach(button => {
            button.setAttribute(
                "aria-pressed",
                String(button.dataset.themeChoice === theme)
            );
        });

    byId("theme-toggle").innerHTML =
        icon(theme === "dark" ? "moon" : "sun");

    byId("theme-toggle").title = fwText("Theme: {}", fwText(theme));
}

let dualPane = readPreference("fileworks.dualPane", "false") === "true";

function animateEntrance(element) {
    if (!element || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    element.animate([{opacity: .55, transform: "translateY(4px)"}, {opacity: 1, transform: "none"}],
        {duration: 165, easing: "ease-out"});
}

function applyDualPane(enabled) {
    const opening = enabled && !dualPane;
    dualPane = enabled;

    byId("secondary-panel").hidden = !enabled;
    if (opening) animateEntrance(byId("secondary-panel"));
    byId("panels").classList.toggle("dual", enabled);
    byId("dual-toggle").setAttribute("aria-pressed", String(enabled));

    savePreference("fileworks.dualPane", String(enabled));
    byId("settings-dual-pane").checked = enabled;
}

async function connectBackend() {
    if (!window.__TAURI__?.core?.invoke) {
        byId("connection").textContent = fwText("Browser preview");
        return;
    }

    try {
        const version =
            await window.__TAURI__.core.invoke("app_version", { locale: globalThis.fileonautLocale });

        byId("version").textContent = `v${version}`;
        byId("connection").textContent = fwText("Core connected");
    } catch {
        byId("connection").textContent = fwText("Core unavailable");
    }
}

renderIcons();
installDockMagnification();
buildNavigation();
buildDashboard();
selectPage("explorer");
applyTheme(theme);
applyDualPane(dualPane);

byId("dual-toggle").addEventListener("click", () => {
    applyDualPane(!dualPane);
});

byId("theme-toggle").addEventListener("click", () => {
    const choices = ["system", "light", "dark"];
    applyTheme(choices[(choices.indexOf(theme) + 1) % choices.length]);
});

document.querySelectorAll("[data-theme-choice]")
    .forEach(button => {
        button.addEventListener("click", () => {
            applyTheme(button.dataset.themeChoice);
        });
    });

connectBackend();
byId("settings-dual-pane").addEventListener("change", event => {
    if (event.target.checked !== dualPane) {
        byId("dual-toggle").click();
    }
});
