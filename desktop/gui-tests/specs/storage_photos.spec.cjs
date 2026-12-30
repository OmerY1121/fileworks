"use strict";
const {test,expect}=require("../fixtures.cjs");
async function open(page,options={}){
    await page.addInitScript(options=>{
        const mock={calls:[],rejectScan:null};window.__photoMock=mock;
        const side=i=>({displayPath:`/data/photo-${i}.png`,width:2,height:1,logicalBytes:"8",resolutionPixels:"2",format:"Png",preview:{width:2,height:1,byteLength:8,format:"RGBA8"}});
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
                case "storage_scan_similar_photos":if(options.pending)return new Promise((resolve,reject)=>{mock.rejectScan=reject;});return {jobId:args.jobId,complete:!options.partial,scanComplete:true,photoLimitReached:!!options.partial,scanCompletion:"Finished",searchStop:"Finished",photoCount:2,matchCount:1,exactDuplicatesGuaranteed:false,automaticDeletionAllowed:false};
                case "storage_photo_page":return [0,1].map(i=>({photoIndex:i,path:`/data/photo-${i}.png`,displayPath:`/data/photo-${i}.png`,width:2,height:1,logicalBytes:"8",format:"Png"}));
                case "storage_photo_match_page":return [{matchIndex:0,firstPhotoIndex:0,secondPhotoIndex:1,distance:0,hashSimilarityPercent:100}];
                case "storage_open_photo_comparison":return {comparisonId:"1",matchIndex:0,first:side(0),second:side(1),distance:0,hashSimilarityPercent:100,sourceReportComplete:!options.partial,recommendedKeep:null,selectedKeep:null,recommendationBasis:"ResolutionOnly",originalityGuaranteed:false,automaticDeletionAllowed:false};
                case "storage_photo_preview":return new Uint8Array(options.badPreview?[1]:[255,0,0,255,0,255,0,255]).buffer;
                case "storage_select_photo":return {comparisonId:args.comparisonId,selectedKeep:args.side,automaticDeletionAllowed:false};
                case "storage_close_photo_comparison":case "storage_cancel_photo_scan":case "storage_clear_photo_scan":return true;
                default:return null;
            }
        }}};
    },options);
    await page.goto("/");await page.getByRole("button",{name:"Disk tools",exact:true}).click();return page.locator("#storage-studio-view");
}
async function scan(view){
    await view.getByRole("button",{name:"File and folder sizes",exact:true}).click();await view.getByLabel("Directory path").fill("/data");await view.getByRole("button",{name:"Start scan"}).click();await expect(view.getByRole("button",{name:"Clear scan",exact:true})).toBeEnabled();await view.getByRole("button",{name:"Back to overview"}).click();await view.getByRole("button",{name:"Similar photos",exact:true}).click();await view.getByRole("button",{name:"Find similar photos"}).click();
}
test("photo lists require directory and show bounded match and photo pages",async({page})=>{
    const view=await open(page);await view.getByRole("button",{name:"Similar photos",exact:true}).click();await expect(view.getByRole("button",{name:"Find similar photos"})).toBeDisabled();await view.getByRole("button",{name:"Back to overview"}).click();await scan(view);await expect(view.getByRole("button",{name:"Compare match 1"})).toBeVisible();await view.getByRole("button",{name:"Photos",exact:true}).click();await expect(view.getByText("/data/photo-0.png",{exact:true})).toBeVisible();const calls=await page.evaluate(()=>window.__photoMock.calls);expect(calls.find(c=>c.command==="storage_photo_page").args).toMatchObject({offset:0,limit:50,directoryJobId:calls.find(c=>c.command==="storage_scan_directory").args.jobId});
});
test("comparison paints RGBA previews and records advisory preference only",async({page})=>{
    const view=await open(page);await scan(view);await view.getByRole("button",{name:"Compare match 1"}).click();const first=view.getByRole("img",{name:"First photo preview"});await expect(first).toBeVisible();await expect(view.getByRole("img",{name:"Second photo preview"})).toBeVisible();expect(await first.evaluate(c=>Array.from(c.getContext("2d").getImageData(0,0,1,1).data))).toEqual([255,0,0,255]);await view.getByRole("button",{name:"Prefer second photo"}).click();await expect(view.getByText("Selected preference: Second photo.")).toBeVisible();await view.getByRole("button",{name:"Back to overview"}).click();await view.getByRole("button",{name:"Similar photos",exact:true}).click();await expect(view.getByText("Selected preference: Second photo.")).toBeVisible();await view.getByRole("button",{name:"Clear preference"}).click();await expect(view.getByText("No preference selected.")).toBeVisible();await view.getByRole("button",{name:"Close comparison"}).click();await expect(first).toHaveCount(0);expect(await page.evaluate(()=>window.__photoMock.calls.some(c=>/cleanup|delete/.test(c.command)))).toBe(false);
});
test("partial photo results remain advisory and invalid previews are released",async({page})=>{
    const view=await open(page,{partial:true,badPreview:true});await scan(view);await expect(view.getByText("Incomplete photo scan. Matches are partial.")).toBeVisible();await view.getByRole("button",{name:"Compare match 1"}).click();await expect(view.getByText("Invalid preview bytes",{exact:true})).toBeVisible();await expect(view.locator("canvas")).toHaveCount(0);expect(await page.evaluate(()=>window.__photoMock.calls.some(c=>c.command==="storage_close_photo_comparison"))).toBe(true);
});
test("photo cancellation and directory clearing invalidate the session",async({page})=>{
    const view=await open(page,{pending:true});await scan(view);await view.getByRole("button",{name:"Cancel photo scan"}).click();await expect(view.getByText("Cancellation requested; waiting for scan to stop.")).toBeVisible();await page.evaluate(()=>window.__photoMock.rejectScan("Photo scan cancelled"));await expect(view.getByText("Photo scan cancelled",{exact:true})).toBeVisible();await view.getByRole("button",{name:"Show folder sizes"}).click();await view.getByRole("button",{name:"Clear scan",exact:true}).click();await expect(view.getByText("Scan cleared.")).toBeVisible();await view.getByRole("button",{name:"Back to overview"}).click();await view.getByRole("button",{name:"Similar photos",exact:true}).click();await expect(view.getByRole("button",{name:"Find similar photos"})).toBeDisabled();
});
