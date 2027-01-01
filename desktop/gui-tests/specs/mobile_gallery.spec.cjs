"use strict";
const {test,expect}=require("../fixtures.cjs");
const {installWorkspaceMock}=require("../workspace-mock.cjs");
const {writeFile}=require("node:fs/promises");

test("capture desktop views for mobile review",async({page},info)=>{
    await installWorkspaceMock(page);
    await page.setViewportSize({width:1280,height:820});
    await page.addInitScript(()=>{
        localStorage.setItem("fileworks.legal.locale","tr");
        localStorage.setItem("fw.autoFolder","off");
        localStorage.setItem("fw.copyMB","50");
        localStorage.setItem("fileworks.dualPane","true");
        localStorage.setItem("fw.recentCopyStats",JSON.stringify([
            {at:Date.now(),bytes:2400000000,seconds:50},
            {at:Date.now()-60000,bytes:690000000,seconds:12}
        ]));
    });
    await page.goto("/");
    await page.waitForFunction(()=>typeof selectPage==="function" && !!window.fwDesk);
    const images=[];
    for(const [key,name] of [["home","Ana sayfa"],["explorer","Dosyalar"],["queue","İşlem sırası"],
        ["history","Geçmiş"],["settings","Ayarlar"]]){
        await page.evaluate(id=>selectPage(id),key);
        if(key==="queue")await expect(page.locator("#fw-copy-limit")).toHaveValue("50");
        if(key==="history"){
            await page.locator("#fw-copy-list").evaluate(list=>{list.parentNode.open=true;});
            await expect(page.locator("#fw-copy-list")).toContainText("48 MB/s");
        }
        await page.evaluate(async()=>{
            await document.fonts.ready;
            await new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)));
        });
        const png=await page.screenshot({animations:"disabled",path:info.outputPath(key+".png")});
        images.push('<h2>'+name+'</h2><img alt="'+name+'" width="1280" height="820" src="data:image/png;base64,'+png.toString("base64")+'">');
    }
    const html='<!doctype html><html lang="tr"><meta charset="utf-8">'+
        '<meta name="viewport" content="width=device-width,initial-scale=1">'+
        '<title>Fileonaut 1.0.0</title><style>body{margin:12px;background:#121212;color:#eee;font:16px system-ui}'+
        'img{width:100%;height:auto}h2{margin:2em 0 .5em;font-size:18px}</style>'+
        '<h1>Fileonaut 1.0.0</h1><p>Test verileriyle masaüstü arayüzü</p>'+images.join("")+'</html>';
    const path=info.outputPath("fileworks.html");
    await writeFile(path,html);
    await info.attach("Fileonaut",{path,contentType:"text/html"});
});
