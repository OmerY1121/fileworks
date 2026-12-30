"use strict";
const {test,expect}=require("../fixtures.cjs");
async function open(page){
    await page.addInitScript(()=>{
        const event=(path,sequence=1)=>({sequence,observedAt:"1796720000",initial:sequence===1,pathChanged:sequence>1,contentChanged:false,metadataChanged:false,observation:{displayPath:path,blake3:"a".repeat(64),logicalBytes:"8",allocatedBytes:null,category:"Other",hidden:false,readonly:false}});
        const record=(id,path,source=null,sequence=1)=>({id,associatedSource:source,latest:event(path,sequence),historicalObservation:true});
        const mock={calls:[],records:[record("source","/data/original.txt")]};window.__passportMock=mock;
        window.__TAURI__={dialog:{open:async()=>"/data"},core:{async invoke(command,args={}){
            mock.calls.push({command,args});
            switch(command){
                case "app_version":return "0.8.0";
                case "home_directory":return "/data";
                case "list_directory":return {path:args.path,parent:null,entries:[],skipped:0};
                case "recycle_supported":return false;
                case "list_operation_history":return [];
                case "storage_volume_page":return {total:0,offset:0,volumes:[]};
                case "storage_scan_directory":return {jobId:args.jobId,root:args.root,complete:true,completion:"Finished",logicalBytes:"16",fileCount:2,directoryCount:1,emptyDirectoryCount:0};
                case "storage_scope_summary":return {displayPath:"/data",parentIndex:null,logicalBytes:"16",fileCount:"2",directFileCount:"2",childDirectoryCount:0,complete:true};
                case "storage_scope_page":return [];
                case "storage_clear_scan":return true;
                case "storage_file_page":return [{displayPath:"/data/moved.txt",logicalBytes:"8"},{displayPath:"/data/copy.txt",logicalBytes:"8"}].slice(args.offset,args.offset+args.limit);
                case "storage_passport_page":return mock.records.slice(args.offset,args.offset+args.limit);
                case "storage_passport_get":return mock.records.find(r=>r.id===args.passportId);
                case "storage_passport_history":{const r=mock.records.find(r=>r.id===args.passportId);return Array.from({length:r.latest.sequence},(_,i)=>i===0&&r.latest.sequence>1?event("/data/original.txt"):event(r.latest.observation.displayPath,i+1)).slice(args.offset,args.offset+args.limit);}
                case "storage_passport_track":{const r=record("new","/data/moved.txt");mock.records.push(r);return r;}
                case "storage_passport_refresh":{const r=record(args.passportId,"/data/moved.txt",null,2);mock.records=mock.records.map(old=>old.id===r.id?r:old);return r;}
                case "storage_passport_associate":{const r=record("copy","/data/copy.txt",args.sourceId);mock.records.push(r);return r;}
                case "storage_passport_export":return JSON.stringify({schema_version:1,passport:mock.records.find(r=>r.id===args.passportId)});
                case "storage_passport_delete":mock.records=mock.records.filter(r=>r.id!==args.passportId);return args.confirmed;
                case "storage_passport_clear_all":if(args.confirmed)mock.records=[];return null;
                default:return null;
            }
        }}};
    });
    await page.goto("/");await page.getByRole("button",{name:"Disk tools",exact:true}).click();return page.locator("#storage-studio-view");
}
async function passport(view){await view.getByRole("button",{name:"File changes",exact:true}).click();await expect(view.getByRole("button",{name:"Open Passport source"})).toBeVisible();}
async function scan(view){await view.getByRole("button",{name:"File and folder sizes",exact:true}).click();await view.getByLabel("Directory path").fill("/data");await view.getByRole("button",{name:"Start scan"}).click();await expect(view.getByRole("button",{name:"Clear scan",exact:true})).toBeEnabled();await view.getByRole("button",{name:"Back to overview"}).click();}
async function selectSource(view){await view.getByRole("button",{name:"Open Passport source"}).click();await expect(view.getByRole("button",{name:"Export Passport JSON"})).toBeEnabled();await expect(view.getByRole("button",{name:"Load observation history"})).toBeEnabled();}
test("stored Passport history and private JSON export work without a directory scan",async({page})=>{const view=await open(page);await passport(view);await expect(view.getByRole("button",{name:"Track selected file"})).toBeDisabled();await selectSource(view);await expect(view.getByText("Initial observation",{exact:true}).first()).toBeVisible();await view.getByRole("button",{name:"Export Passport JSON"}).click();await expect(view.getByLabel("Passport JSON export")).toBeVisible();expect(JSON.parse(await view.getByLabel("Passport JSON export").inputValue()).passport.id).toBe("source");});
test("tracking uses actual scanned file index and refreshes records",async({page})=>{const view=await open(page);await scan(view);await passport(view);await view.getByRole("button",{name:"Load scanned files"}).click();await view.getByRole("button",{name:"Select file 1",exact:true}).click();await view.getByRole("button",{name:"Track selected file"}).click();await expect(view.getByText("Passport ID: new",{exact:true})).toBeVisible();await expect(view.getByRole("button",{name:"Open Passport new"})).toBeVisible();const calls=await page.evaluate(()=>window.__passportMock.calls);expect(calls.find(c=>c.command==="storage_passport_track").args).toEqual({directoryJobId:calls.find(c=>c.command==="storage_scan_directory").args.jobId,fileIndex:0});});
test("refresh and association use explicitly selected identity and independent copy",async({page})=>{const view=await open(page);await scan(view);await passport(view);await selectSource(view);await view.getByRole("button",{name:"Load scanned files"}).click();await view.getByRole("button",{name:"Select file 1",exact:true}).click();page.once("dialog",d=>d.accept());await view.getByRole("button",{name:"Refresh Passport from selected file"}).click();await expect(view.getByText("Path changed",{exact:true}).first()).toBeVisible();await expect(view.getByRole("button",{name:"Associate selected file as copy"})).toBeEnabled();await view.getByRole("button",{name:"Select file 2",exact:true}).click();page.once("dialog",d=>d.accept());await view.getByRole("button",{name:"Associate selected file as copy"}).click();await expect(view.getByText("Associated source: source",{exact:true})).toBeVisible();const calls=await page.evaluate(()=>window.__passportMock.calls);expect(calls.find(c=>c.command==="storage_passport_associate").args).toMatchObject({sourceId:"source",fileIndex:1});});
test("record removal needs confirmation and does not call filesystem deletion",async({page})=>{const view=await open(page);await passport(view);await selectSource(view);page.once("dialog",d=>d.dismiss());await view.getByRole("button",{name:"Remove Passport record"}).click();expect(await page.evaluate(()=>window.__passportMock.calls.some(c=>c.command==="storage_passport_delete"))).toBe(false);page.once("dialog",d=>d.accept());await view.getByRole("button",{name:"Remove Passport record"}).click();await expect(view.getByText("No records on this page.")).toBeVisible();page.once("dialog",d=>d.accept());await view.getByRole("button",{name:"Remove all Passport records"}).click();await expect.poll(()=>page.evaluate(()=>window.__passportMock.calls.some(c=>c.command==="storage_passport_clear_all"&&c.args.confirmed))).toBe(true);expect(await page.evaluate(()=>window.__passportMock.calls.filter(c=>/delete|trash|cleanup/.test(c.command)).map(c=>c.command))).toEqual(["storage_passport_delete"]);});
