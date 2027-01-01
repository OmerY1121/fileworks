"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const source = fs.readFileSync(path.join(__dirname, "../ui/storage_studio.js"), "utf8");

class MockElement {
    constructor(tag) {
        this.tagName = tag;
        this.children = [];
        this.dataset = {};
        this.attributes = new Map();
        this.listeners = new Map();
        this.hidden = false;
        this.textContent = "";
        this.className = "";
    }
    append(...children) { this.children.push(...children); }
    replaceChildren(...children) { this.children = children; }
    setAttribute(key, value) { this.attributes.set(key, value); }
    addEventListener(key, value) { this.listeners.set(key, value); }
    click() { this.listeners.get("click")?.(); }
    focus() { this.focused = true; }
}

function setup() {
    const root = new MockElement("section");
    const context = vm.createContext({
        HTMLElement: MockElement,
        icon: () => "",
        document: {
            createElement: tag => new MockElement(tag),
            getElementById: id => id === "storage-studio-view" ? root : null
        }
    });
    vm.runInContext(source, context);
    const studio = context.FileonautStorageStudio;
    return { root, studio, controller: studio.controller() };
}

function all(node, predicate) {
    return [
        ...(predicate(node) ? [node] : []),
        ...node.children.flatMap(child => all(child, predicate))
    ];
}

function find(root, className) {
    const nodes = all(root, node => node.className === className);
    assert.equal(nodes.length, 1);
    return nodes[0];
}

test("Storage Studio mounts nine unique feature cards in three groups", () => {
    const { root, studio, controller } = setup();
    const ids = Array.from(studio.panelIds());
    assert.equal(ids.length, 9);
    assert.equal(new Set(ids).size, 9);
    assert.equal(all(root, node => node.className === "fw-storage-group").length, 3);
    assert.deepEqual(all(root, node => node.className === "fw-storage-card").map(node => node.dataset.storagePanel), ids);
    assert.equal(controller.activePanel(), null);
    assert.equal(find(root, "fw-storage-panel").hidden, true);
});

test("every feature opens an honest unconnected panel and returns focus", () => {
    const { root, controller } = setup();
    const cards = all(root, node => node.className === "fw-storage-card");
    for (const card of cards) {
        card.click();
        assert.equal(controller.activePanel(), card.dataset.storagePanel);
        assert.equal(find(root, "fw-storage-overview").hidden, true);
        assert.equal(find(root, "fw-storage-panel").hidden, false);
        assert.equal(find(root, "fw-storage-panel-title").focused, true);
        assert.equal(find(root, "fw-storage-notice").children[0].textContent, "Interface not connected yet");
        find(root, "fw-storage-back").click();
        assert.equal(controller.activePanel(), null);
        assert.equal(card.focused, true);
        assert.equal(find(root, "fw-storage-overview").hidden, false);
    }
});

test("unknown panel does not alter active navigation", () => {
    const { controller } = setup();
    assert.equal(controller.open("disk"), true);
    assert.equal(controller.open("not-a-panel"), false);
    assert.equal(controller.activePanel(), "disk");
});

test("registration rejects unknown, invalid and duplicate renderers", () => {
    const { studio } = setup();
    assert.throws(() => studio.registerPanel("unknown", () => {}), /Unknown storage panel/);
    assert.throws(() => studio.registerPanel("disk", null), /Invalid storage panel renderer/);
    studio.registerPanel("disk", () => {});
    assert.throws(() => studio.registerPanel("disk", () => {}), /already registered/);
});

test("registered panels render once per visit and dispose before switching", () => {
    const { root, studio, controller } = setup();
    let renders = 0;
    let disposals = 0;
    studio.registerPanel("disk", body => {
        renders++;
        body.append(new MockElement("input"));
        return () => { disposals++; };
    });
    controller.open("disk");
    controller.open("disk");
    assert.equal(renders, 1);
    assert.equal(find(root, "fw-storage-panel-body").children[0].tagName, "input");
    controller.open("treemap");
    assert.equal(disposals, 1);
    controller.open("disk");
    controller.showHome();
    assert.equal(renders, 2);
    assert.equal(disposals, 2);
    assert.equal(find(root, "fw-storage-panel-body").children.length, 0);
});

test("renderer errors show a safe notice without leaking partial content", () => {
    const { root, studio, controller } = setup();
    studio.registerPanel("disk", body => {
        body.append(new MockElement("input"));
        throw new Error("private details");
    });
    assert.equal(controller.open("disk"), true);
    assert.equal(find(root, "fw-storage-panel-body").children.length, 1);
    assert.equal(find(root, "fw-storage-notice").textContent, "This panel could not be opened.");
    controller.showHome();
    assert.equal(controller.activePanel(), null);
});

test("hidden Storage Studio disposes panel but retains navigation and remounts once", () => {
    const {studio,controller,root}=setup();let mounted=0,disposed=0;
    studio.registerPanel("disk",body=>{mounted++;body.append(new MockElement("div"));return()=>{disposed++;};});
    controller.open("disk");controller.suspend();controller.suspend();
    assert.equal(disposed,1);assert.equal(controller.activePanel(),"disk");assert.equal(find(root,"fw-storage-panel-body").children.length,0);
    assert.equal(controller.open("health"),false);controller.resume();controller.resume();assert.equal(mounted,2);assert.equal(controller.activePanel(),"disk");
});
test("disposal errors cannot break navigation",()=>{
    const {studio,controller}=setup();studio.registerPanel("disk",()=>()=>{throw Error("dispose");});
    controller.open("disk");assert.equal(controller.open("health"),true);assert.equal(controller.activePanel(),"health");
});
