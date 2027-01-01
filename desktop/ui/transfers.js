"use strict";

// Each live operation owns its clock. A repeated counter is not a new sample.
globalThis.fwTransfers=(()=>{
    const dialog=document.createElement("dialog");
    dialog.id="transfer-shade";
    dialog.className="workspace-dialog";
    dialog.setAttribute("aria-label",fwText("Transfers"));
    const close=document.createElement("button");
    close.textContent=fwText("Close");
    close.onclick=()=>dialog.close();
    const heading=document.createElement("h2");
    heading.textContent=fwText("Transfers");
    const empty=document.createElement("p");
    empty.textContent=fwText("No active transfers");
    dialog.append(heading,close,empty);
    document.body.append(dialog);
    const toggle=document.querySelector(".transfer-button");
    const charts=new Set();
    function redraw(){
        if(dialog.open && !document.hidden)for(const draw of charts)draw();
    }
    toggle.onclick=()=>{dialog.showModal();redraw();};
    document.addEventListener("visibilitychange",redraw);
    function sync(){
        const live=!!dialog.querySelector(".transfer-rate");
        empty.hidden=live;
        toggle.classList.toggle("live",live);
    }
    function track(label,source,symbol,total,countItems=false){
        const card=document.createElement("section");
        card.className="transfer-rate";
        const title=document.createElement("h3"), rate=document.createElement("b");
        title.textContent=label+" · "+source;
        const stats=document.createElement("p");
        const canvas=document.createElement("canvas");
        canvas.width=540;
        canvas.height=90;
        card.append(title,rate,canvas,stats);
        dialog.append(card);
        sync();
        const start=performance.now(), points=[];
        let value=0,position=0,time=start,speed=0,done=false;
        const quantity=n=>countItems?String(n):formatFileSize(n);
        const unit=countItems?fwText("items/s"):"MB/s";
        const format=n=>(n/(countItems?1:1e6)).toLocaleString(fileonautLocale,{maximumFractionDigits:3})+" "+unit;
        function draw(sample=false){
            const now=performance.now();
            if(now-time>=1500)speed=0;
            if(sample){
                points.push(speed);
                if(points.length>90)points.shift();
            }
            if(!dialog.open || document.hidden)return;
            const average=value*1000/Math.max(1,now-start);
            const seconds=total&&speed?Math.ceil(Math.max(0,total-position)/speed):null;
            rate.textContent=format(speed);
            stats.textContent=quantity(position)+" / "+(total?quantity(total):"—")+" · "+
                fwText("Average")+" "+format(average)+" · "+fwText("Remaining")+" "+
                (seconds==null?"—":Math.floor(seconds/60)+"m "+seconds%60+"s");
            const ctx=canvas.getContext("2d");
            const peak=Math.max(1,...points);
            ctx.clearRect(0,0,540,90);
            ctx.fillStyle="#a9dc14";
            points.forEach((n,i)=>ctx.fillRect((90-points.length+i)*6,90,5,-Math.round(n/peak*88)));
        }
        charts.add(draw);
        draw();
        const timer=setInterval(()=>draw(true),250);
        return {
            report(next,newTotal,current=next){
                if(done)return;
                if(newTotal>0)total=newTotal;
                if(Number.isFinite(current))position=Math.max(position,current);
                if(!Number.isFinite(next)||next<=value)return;
                const now=performance.now();
                speed=(next-value)*1000/Math.max(1,now-time);
                time=now;
                value=next;
                draw();
            },
            finish(){
                if(done)return;
                done=true;
                clearInterval(timer);
                charts.delete(draw);
                card.remove();
                sync();
            }
        };
    }
    return {track};
})();
