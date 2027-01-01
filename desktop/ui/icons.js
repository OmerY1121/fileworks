"use strict";

// Pixel bounds in the transparent artwork. Each SVG symbol clips its own region.
// All instances share one decoded image per sheet, including virtualized rows.
const classicTools = {
    archive: [648,37,166,182],
    compare: [1055,40,171,177],
    duplicates: [27,257,190,180],
    hash: [240,256,164,178],
    flow: [422,247,204,194],
    lock: [647,243,166,197],
    parcel: [841,258,191,174],
    queue: [1053,235,175,203],
    history: [14,454,201,203],
    recovery: [218,461,205,187],
    settings: [429,457,200,198],
    back: [643,478,174,164],
    up: [856,464,153,176],
    reload: [1051,472,180,177],
    star: [18,667,184,180],
    search: [222,665,190,185],
    pdf: [441,667,166,178],
    photo: [633,673,195,165],
    landscape: [842,672,193,166],
    lighthouse: [1050,672,191,166],
    vector: [33,856,165,183],
    file: [237,858,163,181],
    code: [441,856,164,178],
    package: [631,861,198,177],
    csv: [854,856,164,180],
    searchDark: [1043,1049,181,188]
};

const classicDock = {
    copy: [53,49,330,366],
    move: [446,85,366,302],
    edit: [854,49,357,361],
    usage: [25,465,392,303],
    trash: [464,433,315,366],
    storage: [825,525,416,228],
    folder: [34,882,369,303],
    brand: [438,836,380,363],
    home: [840,844,364,353]
};

const classicBounds = new Map();
function registerIcons(sheet, regions) {
    const defs = document.querySelector(".icon-palette defs");
    for (const [name, [x, y, width, height]] of Object.entries(regions)) {
        classicBounds.set(name, [width, height]);
        defs.insertAdjacentHTML("beforeend",
            `<symbol id="fw-icon-${name}" viewBox="${x} ${y} ${width} ${height}" overflow="hidden">
                <use href="#${sheet}"></use>
            </symbol>`);
    }
}
registerIcons("fw-tools", classicTools);
registerIcons("fw-dock", classicDock);

// Small utility controls that have no counterpart in the classic artwork.
const icons = {
    basket:'<path d="M6 11L10 3M18 11L14 3" stroke="#eee" stroke-width="2.5"/><path d="M1 9h22l-3 12H4Z" fill="url(#gold)"/><path d="M7 12l1 6m4-6v6m5-6-1 6" stroke="#92510b" stroke-width="2"/>',
    columns: '<rect x="9" y="2" width="14" height="16" rx="1" fill="url(#fw-paper)"/><path fill="url(#fw-green)" d="M10 4h12v11H10z"/><path fill="url(#gold)" d="m10 13 4-4 2 2 3-4 3 5v3H10Z"/><rect x="1" y="6" width="14" height="16" rx="1" fill="url(#fw-paper)"/><path fill="url(#fw-blue)" d="M2 8h12v6H2z"/><path d="M3 17h10m-10 2h7" stroke="#557394"/>',
    more: [4,12,20].map(y=>`<circle cx="12" cy="${y}" r="2.55" fill="currentColor" stroke="none"/>`).join(""),
    scissors: '<path d="M8 14 19 3 12 15M8 9 19 21 12 9" fill="url(#fw-steel)"/><circle cx="6" cy="7" r="3.5" fill="url(#fw-rust)"/><circle cx="6" cy="17" r="3.5" fill="url(#fw-rust)"/><path d="M5 6h2m-2 10h2" stroke="#ffe4b6"/>',
    sun: '<circle cx="12" cy="12" r="5.5" fill="url(#fw-brass)"/><path d="M12 1v3m0 16v3M1 12h3m16 0h3M4 4l2 2m12 12 2 2m0-16-2 2M6 18l-2 2" stroke="#a46b28"/>',
    moon: '<path fill="url(#fw-blue)" d="M14 2a9 9 0 1 0 8 13C15 18 9 10 14 2z"/><path d="M18 3v5m-2-2h5" stroke="#b48336"/><path d="M5 14a7 7 0 0 0 8 6" stroke="#d7ebf3"/>'
};

function icon(name) {
    if (name === "files") name = "copy";
    if (name === "transfers") name = "compare";
    const size = classicBounds.get(name);
    if (size) {
        const [width, height] = size;
        return `<svg class="tool-icon classic-icon" aria-hidden="true" viewBox="0 0 ${width} ${height}">
            <use href="#fw-icon-${name}" width="${width}" height="${height}"></use>
        </svg>`;
    }
    return `<svg class="tool-icon" viewBox="0 0 24 24"
        fill="none" stroke="#3c3027" stroke-width=".65"
        stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        ${icons[name] || ""}
    </svg>`;
}

function fileSymbol(entry) {
    if (entry.kind === "directory") return "folder";
    const name=entry.name;
    if (/\.(zip|rar|7z|tar|gz)$/i.test(name)) return "package";
    if (/\.png$/i.test(name)) return "landscape";
    if (/\.(webp|bmp)$/i.test(name)) return "lighthouse";
    if (/\.(jpe?g|gif)$/i.test(name)) return "photo";
    if (/\.svg$/i.test(name)) return "vector";
    if (/\.pdf$/i.test(name)) return "pdf";
    if (/\.csv$/i.test(name)) return "csv";
    if (/\.(json|js|html|css|xml|rs|py)$/i.test(name)) return "code";
    return "file";
}
