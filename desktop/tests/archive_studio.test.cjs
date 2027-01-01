"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const ui = path.join(__dirname, "../ui");

const source = fs.readFileSync(
    path.join(ui, "archive_studio.js"),
    "utf8"
);

class MockElement {
    constructor(tag) {
        this.tagName = tag;
        this.children = [];
        this.className = "";
        this.textContent = "";
        this.hidden = false;
        this.attributes = new Map();
        this.listeners = new Map();

        this.classList = {
            toggle: (name, enabled) => {
                const classes = new Set(
                    this.className.split(/\s+/).filter(Boolean)
                );

                if (enabled) {
                    classes.add(name);
                } else {
                    classes.delete(name);
                }

                this.className = [...classes].join(" ");
            }
        };
    }

    append(...children) {
        this.children.push(...children);
    }

    replaceChildren(...children) {
        this.children = children;
    }

    setAttribute(name, value) {
        this.attributes.set(name, value);
    }

    addEventListener(name, callback) {
        this.listeners.set(name, callback);
    }

    click() {
        this.listeners.get("click")?.();
    }
}

function setup(autoMount = false) {
    const root = new MockElement("section");
    const symbols = new Set();
    const palette = {
        insertAdjacentHTML(position, markup) {
            assert.equal(position, "beforeend");
            const id = markup.match(/<symbol id="([^"]+)"/)?.[1];
            assert.ok(id && !symbols.has(id));
            symbols.add(id);
        }
    };

    root.hidden = true;

    const context = vm.createContext({
        HTMLElement: MockElement,

        document: {
            createElement: tag => new MockElement(tag),
            querySelector: selector => selector === ".icon-palette defs" ? palette : null,

            getElementById: id => {
                return autoMount && id === "archive-studio-view"
                    ? root
                    : null;
            }
        }
    });

    vm.runInContext(fs.readFileSync(path.join(ui, "icons.js"), "utf8"), context);
    assert.ok(symbols.has("fw-icon-archive"));
    assert.ok(symbols.has("fw-icon-brand"));
    vm.runInContext(source, context);

    return {
        root,
        studio: context.FileonautArchiveStudio
    };
}

function find(node, predicate) {
    if (predicate(node)) {
        return node;
    }

    for (const child of node.children) {
        const result = find(child, predicate);

        if (result) {
            return result;
        }
    }

    return null;
}

test("registers eight unique operation IDs", () => {
    const { studio } = setup();

    const ids = studio.operationIds();

    assert.equal(ids.length, 8);
    assert.equal(new Set(ids).size, 8);

    for (const id of [
        "create",
        "extract",
        "inspect",
        "xray",
        "diff",
        "verified",
        "simulate",
        "advise"
    ]) {
        assert.ok(ids.includes(id));
    }
});

test("rejects invalid panel registrations", () => {
    const { studio } = setup();

    assert.throws(() => {
        studio.registerPanel("unknown", () => {});
    });

    assert.throws(() => {
        studio.registerPanel("create", null);
    });
});

test("automatically mounts without revealing hidden view", () => {
    const { root } = setup(true);

    assert.equal(root.children.length, 1);
    assert.equal(root.hidden, true);

    assert.equal(
        root.children[0].className,
        "fw-archive-studio"
    );
});

test("opens every archive operation panel", () => {
    const { studio, root } = setup();

    const controller = studio.mount(root);

    assert.equal(controller.activeOperation(), null);

    for (const id of studio.operationIds()) {
        assert.equal(controller.open(id), true);
        assert.equal(controller.activeOperation(), id);
    }

    controller.showHome();

    assert.equal(controller.activeOperation(), null);
});

test("supports sidebar buttons and overview navigation", () => {
    const { studio, root } = setup();

    const controller = studio.mount(root);

    const create = find(root, node => {
        return node.tagName === "button"
            && node.textContent === "Create archive";
    });

    assert.ok(create);

    create.click();

    assert.equal(
        controller.activeOperation(),
        "create"
    );

    assert.equal(
        create.attributes.get("aria-pressed"),
        "true"
    );

    const back = find(root, node => {
        return node.className === "fw-archive-back";
    });

    assert.ok(back);

    back.click();

    assert.equal(controller.activeOperation(), null);

    assert.equal(
        create.attributes.get("aria-pressed"),
        "false"
    );
});

test("renders registered operation panels", () => {
    const { studio, root } = setup();

    studio.registerPanel("create", body => {
        const content = new MockElement("p");

        content.textContent = "Create panel content";

        body.append(content);
    });

    const controller = studio.mount(root);

    controller.open("create");

    assert.ok(find(root, node => {
        return node.textContent === "Create panel content";
    }));
});

test("unknown operation does not replace active panel", () => {
    const { studio, root } = setup();

    const controller = studio.mount(root);

    controller.open("inspect");

    assert.equal(controller.open("unknown"), false);

    assert.equal(
        controller.activeOperation(),
        "inspect"
    );
});

test("integrates with existing application navigation", () => {
    const html = fs.readFileSync(
        path.join(ui, "index.html"),
        "utf8"
    );

    const app = fs.readFileSync(
        path.join(ui, "app.js"),
        "utf8"
    );

    assert.ok(
        html.includes('href="archive_studio.css"')
    );

    assert.ok(
        html.includes('src="archive_studio.js"')
    );

    assert.ok(
        html.includes(
            'id="archive-studio-view" class="tool-view" hidden'
        )
    );

    assert.ok(
        app.includes(
            '["archive-studio", fwText("Archives")'
        )
    );

    const pages = app.match(
        /const toolPages\s*=\s*\[([^\]]+)\]/
    );

    assert.ok(pages);

    for (const id of [
        "archive-studio",
        "hash",
        "compare",
        "duplicates",
        "queue",
        "history",
        "recovery"
    ]) {
        assert.ok(pages[1].includes(`"${id}"`));
    }
});

test("preserves operation panels during navigation", () => {
    const { studio, root } = setup();

    let renderCount = 0;

    studio.registerPanel("create", body => {
        renderCount++;

        const content = new MockElement("p");
        content.textContent = "Persistent archive result";

        body.append(content);
    });

    const controller = studio.mount(root);

    controller.open("create");
    controller.open("inspect");
    controller.showHome();
    controller.open("create");

    assert.equal(renderCount, 1);

    assert.ok(find(root, node => {
        return node.textContent === "Persistent archive result";
    }));
});
