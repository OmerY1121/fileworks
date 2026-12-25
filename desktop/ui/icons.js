"use strict";

const icons = {
    home: '<path fill="url(#fw-paper)" d="M5 10v11h14V10l-7-6z"/><path fill="url(#fw-rust)" d="m2 11 10-9 10 9-2 2-8-7-8 7z"/><path fill="#557990" d="M9 21v-7h6v7"/><path d="M6 17h1m10 0h1" stroke="#9b754c"/>',
    folder: '<path fill="#ad743c" d="M2 6h8l2 3h10v11H2z"/><path fill="url(#fw-brass)" d="M3 10h19l-2 11H2z"/><path d="M5 12h14" stroke="#fff1ae"/><path d="M14 18h4" stroke="#996326"/>',
    file: '<path fill="url(#fw-paper)" d="M5 2h9l5 5v15H5z"/><path fill="#adbdc7" d="M14 2v5h5"/><path d="M8 11h8m-8 3h8m-8 3h5" stroke="#75909e"/>',
    files: '<path fill="url(#fw-steel)" d="M2 3h12v16H2z"/><path fill="url(#fw-paper)" d="M9 6h9l4 4v12H9z"/><path fill="#b7c8d3" d="M18 6v4h4"/><path d="M4 7h3m5 7h7m-7 3h7" stroke="#648292"/>',
    compare: '<path fill="url(#fw-blue)" d="M2 4.5h13V1l7 6-7 6V9.5H2z"/><path fill="url(#fw-green)" d="M22 19.5H9V23l-7-6 7-6v3.5h13z"/><path d="M5 6.5h10m-5 10h9" stroke="#e2f3dd"/>',
    archive: '<path fill="url(#fw-brass)" d="M3 7h18v14H3z"/><path fill="url(#fw-steel)" d="M2 3h20v5H2z"/><path d="M5 5h14m-14 5h14" stroke="#f3e4c0"/><rect x="8" y="12" width="8" height="5" fill="url(#fw-paper)"/><path d="M10 14h4" stroke="#a95332"/>',
    copy: '<rect x="2" y="2" width="13" height="16" fill="url(#fw-blue)"/><path d="M5 5h7m-7 3h4" stroke="#d9edfb"/><rect x="9" y="7" width="13" height="15" fill="url(#fw-paper)"/><path d="M12 11h7m-7 3h7m-7 3h5" stroke="#758e99"/>',
    duplicates: '<rect x="3" y="2" width="14" height="16" rx="1" fill="url(#fw-brass)"/><rect x="7" y="6" width="14" height="16" rx="1" fill="url(#fw-brass)"/><path d="M9 8h10" stroke="#fff1bc"/><path d="M10 12h8m-8 4h8" stroke="#543923" stroke-width="2"/>',
    hash: '<rect x="3" y="3" width="18" height="18" rx="2" fill="url(#fw-green)"/><path d="M6 5h12" stroke="#b7e9bb"/><path stroke="#244f46" stroke-width="2" d="M10 7 8 17m8-10-2 10M7 10h11M6 14h11"/><path stroke="#e2f7db" d="M10 6 8 16m8-10-2 10M7 9h11M6 13h11"/>',
    queue: '<path fill="url(#fw-paper)" d="M5 4h14v18H5z"/><path fill="url(#fw-brass)" d="M9 2h6v5H9z"/><path d="M8 11h1m-1 4h1m-1 4h1" stroke="#508555" stroke-width="2"/><path d="M12 11h4m-4 4h4m-4 4h4" stroke="#68788c"/>',
    flow: '<path d="M12 8v5m-6 4v-4h12v4" stroke="#618492" stroke-width="2"/><rect x="8" y="2" width="8" height="6" rx="1" fill="url(#fw-blue)"/><rect x="2" y="16" width="8" height="6" rx="1" fill="url(#fw-brass)"/><rect x="14" y="16" width="8" height="6" rx="1" fill="url(#fw-green)"/><path d="M10 4h4M4 18h4m8 0h4" stroke="#fff1cf"/>',
    history: '<circle cx="12" cy="12" r="10" fill="url(#fw-brass)"/><circle cx="12" cy="12" r="7.5" fill="url(#fw-paper)"/><path d="M12 7v5l3 2m-3 4v1m6-7h1m-14 0h1"/><circle cx="12" cy="12" r="1" fill="#a64e39"/>',
    recovery: '<circle cx="12" cy="12" r="10" fill="url(#fw-rust)"/><path d="m5 4 5 5m9-5-5 5m-9 11 5-5m9 5-5-5" stroke="#fbecd1" stroke-width="3"/><circle cx="12" cy="12" r="5" fill="#f9f0dc"/><path d="m9 12 2 2 4-4" stroke="#506840" stroke-width="1.7"/>',
    settings: '<path fill="url(#fw-steel)" d="M10 2h4l1 3 2 1 3-1 2 3-2 3v2l2 3-2 3-3-1-2 1-1 3h-4l-1-3-2-1-3 1-2-3 2-3v-2L2 8l2-3 3 1 2-1z"/><circle cx="12" cy="12" r="5" fill="#e0eae7"/><circle cx="12" cy="12" r="2.7" fill="#405e67"/><path d="M7 8a7 7 0 0 1 6-3" stroke="#f1f5e9"/>',
    storage: '<path fill="url(#fw-steel)" d="M5 4h14l3 10v6H2v-6z"/><path fill="#526e7c" d="M2 14h20v6H2z"/><path d="M6 7h12M6 16h6" stroke="#e8f1ec"/><path d="M17 17h2" stroke="#d1e78d" stroke-width="2"/>',
    columns: '<rect x="2" y="4" width="20" height="16" rx="1" fill="url(#fw-paper)"/><path fill="url(#fw-blue)" d="M2 4h20v4H2z"/><path d="M12 8v12m-7-9h4m-4 4h4m6-4h4m-4 4h4" stroke="#546e7d"/>',
    back: '<path fill="url(#fw-blue)" d="m2 12 8-8v5h11v6H10v5z"/><path d="m5 12 3-3m3 2h8" stroke="#d7eff9"/>',
    up: '<path fill="url(#fw-green)" d="m12 2 9 9h-5v10H8V11H3z"/><path d="m12 5-4 4m2 4v5" stroke="#e6efc5"/>',
    scissors: '<path d="M8 14 19 3 12 15M8 9 19 21 12 9" fill="url(#fw-steel)"/><circle cx="6" cy="7" r="3.5" fill="url(#fw-rust)"/><circle cx="6" cy="17" r="3.5" fill="url(#fw-rust)"/><path d="M5 6h2m-2 10h2" stroke="#ffe4b6"/>',
    edit: '<path fill="url(#fw-paper)" d="M3 3h12v18H3z"/><path fill="url(#fw-brass)" d="m8 13 10-10 4 4-10 10-5 1z"/><path d="m17 5 3 3m-12 7 2 2"/>',
    trash: '<path fill="url(#fw-steel)" d="m5 8 1 13h12l1-13z"/><path fill="url(#fw-blue)" d="M3 5h18v4H3zm6-3h6v3H9z"/><path d="M9 11v7m6-7v7" stroke="#587680"/>',
    sun: '<circle cx="12" cy="12" r="5.5" fill="url(#fw-brass)"/><path d="M12 1v3m0 16v3M1 12h3m16 0h3M4 4l2 2m12 12 2 2m0-16-2 2M6 18l-2 2" stroke="#a46b28"/>',
    moon: '<path fill="url(#fw-blue)" d="M14 2a9 9 0 1 0 8 13C15 18 9 10 14 2z"/><path d="M18 3v5m-2-2h5" stroke="#b48336"/><path d="M5 14a7 7 0 0 0 8 6" stroke="#d7ebf3"/>'
};

function icon(name) {
    return `<svg class="tool-icon" viewBox="0 0 24 24"
        fill="none" stroke="#2e4655" stroke-width="1"
        stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        ${icons[name] || ""}
    </svg>`;
}
