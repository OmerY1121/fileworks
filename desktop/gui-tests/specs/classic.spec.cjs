"use strict";
const {test, expect}=require("../fixtures.cjs");
const {installWorkspaceMock}=require("../workspace-mock.cjs");

test("two Turkish folders reflect selection, capacity and theme without changing paths",async({page},info)=>{
    await installWorkspaceMock(page,[],{recycle:true});
    await page.setViewportSize({width:1536,height:1024});
    await page.addInitScript(()=>{
        localStorage.setItem("fileworks.theme","light");
        localStorage.setItem("fileworks.legal.locale","tr");
        localStorage.setItem("fileworks.dualPane","true");
        document.addEventListener("DOMContentLoaded",()=>{
            const left=["Artwork","Exports","Photos","Brief.pdf","Coast.jpg","Harbour.png","Lighthouse.webp","Layout.svg","Notes.txt","Schedule.json"];
            const right=["2023","2024","2025","Design","Photography","Coast.zip","Index.csv","Notes.txt","Portfolio.pdf"];
            const kb=1024,mb=kb*kb;
            window.__fwWorkspaceMock.handlers={
                storage_probe_volume:({root})=>({space:{usedPercent:root.startsWith("C")?83:94}}),
                list_directory:({path})=>{
                    const primary=path.startsWith("C");
                    const bytes=primary?[330.3*kb,4.4*mb,3*mb,2*mb,120.5*kb,1.3*kb,823]:[45.1*mb,15.5*kb,1.2*kb,3.1*mb];
                    const entries=(primary?left:right).map((name,i)=>({
                        path:path+"\\"+name,name,kind:name.includes(".")?"file":"directory",
                        bytes:name.includes(".")?Math.round(bytes.shift()):null,
                        modified:Date.UTC(2026,11,[26,24,23,22,21,20,19,18,17,16][i],12)/1000
                    }));
                    return {path,parent:path.slice(0,3),entries,skipped:0};
                }
            };
        },{once:true});
    });
    await page.goto("/");
    const inputs=page.locator(".file-panel .path-input");
    for (const [i,path] of ["C:\\Projects\\Coast","D:\\Archive"].entries()){
        await expect(inputs.nth(i)).toBeEnabled();
        await inputs.nth(i).fill(path);
        await inputs.nth(i).press("Enter");
        await expect(page.locator(".panel-header").nth(i)).toContainText(path.split("\\").pop());
    }
    await page.getByText("Brief.pdf",{exact:true}).click();
    await expect(page.locator(".active-panel .panel-status")).toHaveText("10 öğe · 1 seçili");
    await expect(page.locator(".drive-space:visible")).toHaveCount(2);
    await expect(page.locator(".space-track").first()).toHaveAttribute("data-usage","warning");
    await expect(page.locator(".space-track").last()).toHaveAttribute("data-usage","critical");
    await expect(page.locator(".actions .classic-icon use")).toHaveCount(5);
    const art=await page.locator("#primary-panel .file-row .classic-icon use").evaluateAll(
        icons=>icons.map(el=>el.getAttribute("href").replace("#fw-icon-","")));
    expect(art).toEqual(["folder","folder","folder","pdf","photo","landscape","lighthouse","vector","file","code"]);
    await page.mouse.move(1,1);
    for (const theme of ["light","dark"]){
        if(theme==="dark")await page.locator("#theme-toggle").click();
        await expect(page.locator("html")).toHaveAttribute("data-theme",theme);
        await expect(page.locator(".selected .file-size")).toHaveText("330,3 KB");
        await expect(inputs.first()).toHaveValue("C:\\Projects\\Coast");
        await expect(page.locator("#primary-panel .find-field svg:visible use")).toHaveAttribute("href",
            theme==="light"?"#fw-icon-searchDark":"#fw-icon-search");
        const action=page.locator('.actions button[data-file-operation="move"]');
        await action.hover();
        await expect.poll(()=>action.locator("span").evaluate(el=>new DOMMatrix(getComputedStyle(el).transform).a)).toBeGreaterThan(1.50);
        await page.screenshot({path:info.outputPath(theme+".png"),animations:"disabled"});
        await page.mouse.move(1,1);
    }
});

test("file lock inspects only the selected file and renders reported apps as text",async({page})=>{
    await installWorkspaceMock(page);
    await page.goto("/");
    await page.evaluate(()=>{
        window.__fwWorkspaceMock.handlers={fw_file_users:()=>[["<b>Reader</b>",4812]]};
    });
    await page.locator("#primary-panel .file-row").first().click();
    await page.getByRole("button",{name:"File lock",exact:true}).click();
    const d=page.getByRole("dialog",{name:"Apps using this file"});
    await expect(d).toContainText("<b>Reader</b> · PID 4812");
    await expect(d.locator("b")).toHaveCount(0);
    const queries=await page.evaluate(()=>window.__fwWorkspaceMock.calls.filter(c=>c.command==="fw_file_users"));
    expect(queries.map(c=>c.args.path)).toEqual(["C:\\Documents\\data.txt"]);
    await page.keyboard.press("Escape");
    await expect(d).toHaveCount(0);
});

test("closing an active tab skips a disconnected neighbor without deleting it",async({page})=>{
    await installWorkspaceMock(page);
    await page.goto("/");
    const panel=page.locator("#primary-panel");
    const input=panel.locator(".path-input");
    for(const path of ["Z:\\Offline","D:\\Work"]){
        await panel.getByRole("button",{name:"New tab",exact:true}).click();
        await input.fill(path);
        await input.press("Enter");
        await expect(panel.locator(".folder-tabs [aria-pressed=true]")).toHaveAttribute("title",path);
    }
    await page.evaluate(()=>{
        window.__fwWorkspaceMock.handlers={list_directory:({path})=>{
            if(path.startsWith("Z:"))throw Error("Drive disconnected");
            return {path,parent:null,entries:[],skipped:0};
        }};
    });
    await panel.getByRole("button",{name:"Close tab",exact:true}).click();
    await expect(input).toHaveValue("C:\\Documents");
    await expect(panel.locator(".folder-tabs [aria-pressed]")).toHaveCount(2);
    await expect(panel.locator(".folder-tabs")).toContainText("Offline");
});

test("dock magnification follows the pointer, preserves hit areas and respects reduced motion",async({page})=>{
    await installWorkspaceMock(page,[],{recycle:true});
    await page.goto("/");
    const buttons=page.locator(".toolbar.actions button");
    const icons=buttons.locator("span[data-icon]");
    await expect(buttons.first()).toBeDisabled();
    await buttons.first().hover();
    await expect(buttons.first()).toBeDisabled();
    await page.locator("#primary-panel .file-row").first().click();
    const geometry=()=>buttons.evaluateAll(nodes=>nodes.map(n=>n.getBoundingClientRect().toJSON()));
    const bounds=await geometry();
    const transform=i=>icons.nth(i).evaluate(n=>{
        const matrix=new DOMMatrixReadOnly(getComputedStyle(n).transform);
        return {scale:matrix.a, shift:matrix.e};
    });
    const scale=async i=>(await transform(i)).scale;
    const slot=bounds[1], x=slot.x+slot.width/2, y=slot.y+slot.height/2;
    async function moveTo(at) {
        await page.mouse.move(at,y);
        await page.evaluate(async()=>{
            const icons=document.querySelectorAll(".toolbar.actions [data-icon]");
            let previous;
            for (let i=0;i<90;i++){
                await new Promise(requestAnimationFrame);
                const current=Array.from(icons,icon=>icon.style.transform).join("|");
                if (current===previous) return;
                previous=current;
            }
            throw new Error("Dock did not settle");
        });
    }
    await moveTo(x);
    const peak=await scale(1);
    expect(peak).toBeGreaterThan(1.45);
    expect((await transform(0)).shift).toBeLessThan(-5);
    expect((await transform(2)).shift).toBeGreaterThan(5);
    expect(await scale(4)).toBe(1);
    const neighbor=await scale(0);
    await moveTo(x-slot.width*.25);
    const intermediate=await scale(1);
    expect(intermediate).toBeLessThan(peak-.01);
    expect(await scale(0)).toBeGreaterThan(neighbor);
    await moveTo(slot.left);
    expect(await scale(1)).toBeLessThan(intermediate);
    expect(await scale(0)).toBeCloseTo(await scale(1),2);
    for(let i=0;i<5;i++){
        await moveTo(bounds[i].x+bounds[i].width/2);
        expect(await scale(i)).toBeGreaterThan(1.12);
        expect(await geometry()).toEqual(bounds);
        const rect=await icons.nth(i).boundingBox();
        expect(rect.y).toBeGreaterThan(await page.locator("#panels").evaluate(n=>n.getBoundingClientRect().bottom));
    }
    // Reverse direction before the previous motion finishes, then leave the dock.
    await page.mouse.move(x,y);
    await page.mouse.move(bounds[3].x,y);
    await moveTo(x);
    expect(await scale(1)).toBeCloseTo(peak,2);
    await page.mouse.move(2,2);
    await expect(page.locator(".toolbar.actions")).not.toHaveClass(/magnifying/);
    for (const icon of await icons.all()) await expect(icon).toHaveCSS("transform","none");
    await buttons.first().focus();
    await page.keyboard.press("Tab");
    await expect.poll(()=>scale(1)).toBeCloseTo(1.25,2);
    await page.emulateMedia({reducedMotion:"reduce"});
    await buttons.last().hover();
    for (const icon of await icons.all()) await expect(icon).toHaveCSS("transform","none");
});

test("drive usage switches color at 80 and 90 percent and hides invalid readings",async({page})=>{
    await installWorkspaceMock(page);
    await page.goto("/");
    const input=page.locator("#primary-panel .path-input");
    const meter=page.locator("#primary-panel .drive-space");
    const track=meter.locator(".space-track");
    const colors=new Set();
    for(const [used,level] of [[0,"normal"],[79.9,"normal"],[80,"warning"],[89.9,"warning"],[90,"critical"],[100,"critical"],[101,null]]){
        await page.evaluate(used=>{
            window.__fwWorkspaceMock.handlers={storage_probe_volume:()=>({space:{usedPercent:used}})};
        },used);
        const path="C:\\level"+used;
        await input.fill(path);
        await input.press("Enter");
        await expect(page.locator("#primary-panel .panel-header")).toContainText("level"+used);
        if(level===null){await expect(meter).toBeHidden();continue;}
        await expect(meter).toHaveAttribute("aria-valuenow",String(used));
        await expect(track).toHaveAttribute("data-usage",level);
        await expect(track).toHaveCSS("--used",used+"%");
        colors.add(await track.evaluate(n=>getComputedStyle(n).backgroundImage));
    }
    expect(colors.size).toBe(3);
});
