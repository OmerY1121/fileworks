"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const path = require("node:path");
const source = fs.readFileSync(path.join(__dirname, "../ui/compare_studio.js"), "utf8");

class Element {
    constructor(tag) {
        this.tagName = tag.toUpperCase();
        this.children = [];
        this.dataset = {};
        this.value = "";
    }
    append(...nodes) {
        for (const n of nodes) {
            this.children.push(n);
            n.parentNode = this;
            if (this.tagName === "SELECT" && this.children.length === 1) this.value = n.value;
        }
    }
    prepend(node) { this.children.unshift(node); node.parentNode = this; }
    replaceWith(n) {
        const list = this.parentNode.children;
        list[list.indexOf(this)] = n;
        n.parentNode = this.parentNode;
    }
    replaceChildren(...nodes) { this.children = []; this.append(...nodes); }
    setAttribute(k,v) { this[k] = v; }
    addEventListener(k,fn) { this[k] = fn; }
    querySelectorAll() { return []; }
}
function studio() {
    const root = new Element("main");
    const context = {TextEncoder, TextDecoder, Node:Element, document:{
        getElementById:()=>root, createElement:tag=>new Element(tag)
    }};
    const end = source.lastIndexOf("})();");
    assert.ok(end > 0);
    vm.runInNewContext(source.slice(0,end) + `
        globalThis.api = {validatePlan,validatePixels,bytePreview,textPages,showComparison,results,
            showPreview,makeRequest,setFields: v => {fields=v;}};
    })();`,context);
    return context.api;
}
const plan = {session_id:1, plan_id:2, executable:true, requires_original_retention:false,
    operations:[{WriteNewUtf8:{destination:"/target",contents:""}}]};
test("rejects stale session and plan IDs",()=>{
    const ui=studio();
    ui.validatePlan(plan,1,2);
    assert.throws(()=>ui.validatePlan(plan,3,2),/Invalid plan/);
    assert.throws(()=>ui.validatePlan(plan,1,4),/Invalid plan/);
    assert.throws(()=>ui.showPreview({session_id:3,kind:"text",preview:{}},{kind:"text"}),/Unexpected/);
});
test("delete and replacement plans require retention",()=>{
    const ui=studio();
    for(const op of [{DeleteFile:{destination:"/x"}},{CopyFile:{source:"/y",destination:"/x",expected_destination:{}}}]) {
        const data={...plan,operations:[op]};
        assert.throws(()=>ui.validatePlan(data,1,2),/Invalid plan/);
        ui.validatePlan({...data,requires_original_retention:true},1,2);
    }
});
test("unknown and ambiguous operations cannot be approved",()=>{
    const ui=studio();
    for(const op of [{Unknown:{destination:"/x"}},{...plan.operations[0],DeleteFile:{}},{CopyFile:{destination:"/x",source:"/y"}}])
        assert.throws(()=>ui.validatePlan({...plan,operations:[op]},1,2),/Invalid plan/);
});
test("sync deletion requires both safeguards",()=>{
    const ui=studio();
    const fields={left:{value:"/a"},right:{value:"/b"},deletions:{checked:true}};
    ui.setFields(fields);
    assert.throws(()=>ui.makeRequest("sync"),/baseline/);
    fields.bidirectional={checked:true};
    assert.throws(()=>ui.makeRequest("sync"),/baseline/);
    fields.baseline={checked:true};
    assert.equal(ui.makeRequest("sync").propagate_file_deletions,true);
});
test("UTF-8 preview never cuts a character or drops an embedded BOM",()=>{
    const ui=studio();
    const bytes=new TextEncoder().encode("a".repeat(11999)+"🟦");
    assert.equal(ui.bytePreview(bytes,0,bytes.length),"a".repeat(11999)+"\n[Display truncated]");
    assert.equal(ui.bytePreview(new TextEncoder().encode("\ufeff"),0,3),"\ufeff");
    assert.throws(()=>ui.bytePreview(bytes,0,bytes.length+1),/Invalid text/);
});
test("long text preserves surrogate pairs through next and previous pages",()=>{
    const ui=studio(), first="a".repeat(11999);
    const [pre,bar]=ui.textPages(first+"🟦x").children;
    assert.equal(pre.textContent,first);
    bar.children[2].click();
    assert.equal(pre.textContent,"🟦x");
    bar.children[0].click();
    assert.equal(pre.textContent,first);
});
test("rename and JSON reports keep long cells accessible",()=>{
    const ui=studio(), long="x".repeat(12001);
    for(const [kind,result] of [["rename",{matches:[long],ambiguous:[],unmatched_left:[],unmatched_right:[]}],["json",{differences:[{pointer:long,change:"Added"}]}]]) {
        ui.showComparison({kind,result},kind);
        const walk=n=>[n,...n.children.flatMap(walk)];
        assert.ok(walk(ui.results).some(n=>n.textContent==="Next text page" && !n.disabled));
    }
});
test("pixel count and map match actual image dimensions",()=>{
    const ui=studio(), meta={width:2,height:1};
    const pixels={total_pixels:2,different_pixels:1,max_channel_delta:65535,map:{width:2,height:1,rgba:Array(8).fill(0)}};
    const image={left:meta,right:meta,pixels};
    ui.validatePixels(image);
    for(const patch of [{different_pixels:3},{total_pixels:1},{max_channel_delta:65536},{map:{width:1,height:1,rgba:[0,0,0,0]}}])
        assert.throws(()=>ui.validatePixels({...image,pixels:{...pixels,...patch}}),/Invalid/);
    ui.validatePixels({...image,right:{width:1,height:1},pixels:null});
});

test("folder filtering reuses the current order without changing input",()=>{
    const ui=studio();
    let comparisons=0, folds=0;
    const entries=Array.from({length:5000},(_,i)=>{
        const value="row"+String(5000-i).padStart(5,"0");
        return {relative_path:{
            localeCompare(other){comparisons++;return value.localeCompare(other.value);},
            toLowerCase(){folds++;return value;},
            toJSON(){return value;},value
        }, outcome:i%2?"LeftOnly":"RightOnly", left_bytes:i};
    });
    ui.showComparison({kind:"folder",result:{summary:{},entries}},"folder");
    const [, ,controls,content]=ui.results.children;
    const [filter,order,query,apply]=controls.children;
    const first=()=>content.children[0].children[0].children[1].children[0].children[0].textContent;
    assert.equal(first(),'"row00001"');
    const initial=comparisons;
    assert.ok(initial>0);
    assert.equal(folds,0);
    filter.value="RightOnly";
    apply.click();
    assert.equal(first(),'"row00002"');
    assert.equal(comparisons,initial);
    assert.equal(folds,0);
    query.value="ROW0001";
    apply.click();
    assert.equal(first(),'"row00010"');
    assert.equal(folds,2500);
    assert.equal(comparisons,initial);
    order.value="desc";
    apply.click();
    assert.equal(first(),'"row00018"');
    assert.ok(comparisons>initial);
    assert.equal(entries[0].relative_path.value,"row05000");
});
