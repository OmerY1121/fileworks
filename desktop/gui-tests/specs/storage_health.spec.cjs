"use strict";
const {test,expect}=require("../fixtures.cjs");
async function open(page, options={}) {
    await page.addInitScript(options=>{
        const mock={calls:[],bad:false};window.__healthMock=mock;
        const report=request=>({schema_version:1,report_type:"fileworks_storage_assessment",capacity:request.volume?(options.quota?{available:false,reason:"quota_ambiguous"}:{available:true,score:50,level:"needs_attention",total_bytes:"1000",available_bytes:"100",available_percent:10,scope:"filesystem"}):{available:false,reason:"not_requested"},duplicates:{available:false,reason:"not_requested"},recommendations:[options.quota?"capacity_assessment_unavailable":"review_available_space"],privacy:{includes_file_paths:false,includes_file_hashes:false},limitations:{hardware_health_assessment:false,guaranteed_physical_savings:false,cleanup_authorization:mock.bad,assessment_scopes_are_independent:true}});
        window.__TAURI__={core:{async invoke(command,args={}){
            mock.calls.push({command,args});switch(command){
                case "app_version":return "0.7.0";
                case "home_directory":return "/data";
                case "list_directory":return {path:args.path,parent:null,entries:[],skipped:0};
                case "recycle_supported":return false;
                case "list_operation_history":return [];
                case "storage_volume_page":return {offset:0,total:2,volumes:[{root:"/data",displayRoot:"/data",kind:"Fixed",mountId:"42",probeSupported:true},{root:"/network",displayRoot:"/network",kind:"Network",mountId:null,probeSupported:false}]};
                case "storage_health_recommendations":{const r=report(args.request);return {report:r,prioritized_recommendations:r.recommendations.map(kind=>({kind,priority:options.quota?"information":"medium",automatic_action:false})),advisory_only:true,cleanup_authorization:false};}
                case "storage_health_export":return JSON.stringify(report(args.request));
                default:return null;
            }
        }}};
    },options);
    await page.goto("/");await page.getByRole("button",{name:"Storage Studio",exact:true}).click();
    const view=page.locator("#storage-studio-view");await view.getByRole("button",{name:"Storage Health",exact:true}).click();
    await expect(view.getByRole("status").filter({hasText:"Volumes loaded."})).toBeVisible();return view;
}
async function assess(view){await view.getByLabel("Volume for capacity assessment").selectOption("0");await view.getByRole("button",{name:"Assess storage",exact:true}).click();}
test("capacity assessment is advisory and uses exact volume identifiers",async({page})=>{const view=await open(page);await expect(view.getByRole("button",{name:"Assess storage"})).toBeDisabled();await expect(view.getByLabel("Include current duplicate inventory")).toBeDisabled();await expect(view.locator('option[value="1"]')).toBeDisabled();await assess(view);await expect(view.getByText("50/100 · needs attention",{exact:true})).toBeVisible();await expect(view.getByText("Not requested.",{exact:true})).toBeVisible();const calls=await page.evaluate(()=>window.__healthMock.calls);expect(calls.find(c=>c.command==="storage_health_recommendations").args).toEqual({request:{volume:{root:"/data",mountId:"42"},duplicates:null}});});
test("quota ambiguity is unavailable and never displayed as a zero score",async({page})=>{const view=await open(page,{quota:true});await assess(view);await expect(view.getByText("Unavailable: quota ambiguous.")).toBeVisible();await expect(view.getByLabel("Capacity score")).toHaveCount(0);});
test("fresh JSON export has no paths and rejects authorization claims",async({page})=>{const view=await open(page);await assess(view);await view.getByRole("button",{name:"Generate report JSON"}).click();const output=view.getByLabel("Privacy-preserving storage report JSON");await expect(output).toBeVisible();expect(JSON.parse(await output.inputValue()).privacy.includes_file_paths).toBe(false);await page.evaluate(()=>window.__healthMock.bad=true);await view.getByRole("button",{name:"Assess storage"}).click();await expect(view.getByRole("status").filter({hasText:"Invalid storage health response"})).toBeVisible();await expect(output).toBeHidden();});
test("switching workspace unmounts DOM and restores the same Health session",async({page})=>{const view=await open(page);await assess(view);await expect(view.getByText("50/100 · needs attention",{exact:true})).toBeVisible();await page.getByRole("button",{name:"File Explorer",exact:true}).click();await expect(view.locator(".fw-storage-panel-body")).toBeEmpty();await page.getByRole("button",{name:"Storage Studio",exact:true}).click();await expect(view.getByText("50/100 · needs attention",{exact:true})).toBeVisible();const calls=await page.evaluate(()=>window.__healthMock.calls);expect(calls.filter(c=>c.command==="storage_health_recommendations")).toHaveLength(1);});
test("Health controls remain accessible in a narrow dark workspace",async({page})=>{await page.setViewportSize({width:800,height:550});const view=await open(page);await page.getByRole("button",{name:"Settings",exact:true}).click();await page.locator('[data-theme-choice="dark"]').click();await page.getByRole("button",{name:"Storage Studio",exact:true}).click();await expect(page.locator("html")).toHaveAttribute("data-theme","dark");await view.getByLabel("Volume for capacity assessment").focus();await expect(view.getByLabel("Volume for capacity assessment")).toBeFocused();expect(await view.evaluate(node=>node.scrollWidth>node.clientWidth+1)).toBe(false);});
