// SPDX-License-Identifier: GPL-3.0-only
import {fmt, nextUnbuilt, planKey, packMarks, unpackMarks} from './model.js';

const $=id=>document.getElementById(id);

// Completion belongs to a generation plan, unlike inventory, which carries
// over when a new material or a new crop is tried in the same project.
export function setupBuild({stock,chip,viewer,changed,notify}) {
    const grid=$('buildGrid'),deck=$('buildDeck');
    let plans=[],data,key,done,cols,rows,count,selected=0,step=0;
    function load(saved) {
        plans=[];
        if (!Array.isArray(saved)) return;
        for (const item of saved.slice(0,12)) {
            if (typeof item?.key!=='string' || item.key.length>32768 || !Array.isArray(item.runs)) continue;
            const marks=unpackMarks(item.runs,item.count);
            if (marks.size) plans.push({key:item.key,count:item.count,runs:packMarks(marks)});
        }
    }
    function record() {
        plans=plans.filter(item=>item.key!==key);
        if (done.size) plans.unshift({key,count,runs:packMarks(done)});
    }
    function open(result,config) {
        data=result;
        [cols,rows]=result.report.map_tiles;
        count=cols*rows;
        key=planKey(data.report,config);
        const stored=plans.find(item=>item.key===key && item.count===count);
        done=unpackMarks(stored?.runs,count);
        selected=viewer.selection() ?? Math.max(0,nextUnbuilt(count,done,-1));
        viewer.construction(true,selected);
        viewer.marks($('showBuilt').checked?done:null);
        select(selected);
        updateStock();
    }
    function close() {
        if (data) {
            viewer.marks(null);
            viewer.construction(false);
        }
        data=null;
    }
    function select(index) {
        if (!data || !Number.isInteger(index) || index<0 || index>=count) return;
        selected=index;
        const col=index%cols,row=Math.floor(index/cols);
        $('buildTile').textContent='地图 '+(row+1)+'-'+(col+1);
        const [w,h]=data.report.map_pixels;
        const x=col*128,z=row*128+1;
        const item=viewer.tileInfo(row+1,col+1);
        const facts=['相对起点　X '+fmt(x)+'　Z '+fmt(z),
            '有效画幅　'+Math.min(128,w-x)+' × '+Math.min(128,h-z+1)+' 格'];
        if (item) {
            facts.push('方块总数　'+fmt(item.blocks)+' 个');
            if (Number.isInteger(item.min_y) && Number.isInteger(item.max_y))
                facts.push('高度范围　Y '+item.min_y+' – '+item.max_y);
            if (item.wet_leaves) facts.push('含水树叶　'+fmt(item.wet_leaves)+' 片');
        }
        $('buildFacts').textContent=facts.join('\n');
        refresh();
        // Keep the active square visible while moving through big walls
        // with the next / previous keyboard shortcuts.
        for (const [offset,extent,index] of [['scrollLeft','clientWidth',col],['scrollTop','clientHeight',row]]) {
            const pos=index*step+(offset==='scrollTop'?8:0);
            if (pos<deck[offset]) deck[offset]=pos;
            else if (pos+step>deck[offset]+deck[extent]) deck[offset]=pos+step-deck[extent];
        }
    }
    function refresh() {
        const complete=done.has(selected);
        $('buildCount').textContent=fmt(done.size)+' / '+fmt(count)+' 张';
        $('buildMeter').style.width=100*done.size/count+'%';
        $('buildSize').textContent=cols+' 列 × '+rows+' 行';
        $('markBuilt').lastChild.textContent=complete?'撤回完成':'标记完成';
        $('markBuilt').classList.toggle('active',complete);
        $('markBuilt').setAttribute('aria-pressed',complete);
        $('nextUnbuilt').disabled=done.size===count;
        $('buildNotice').textContent=done.size===count?'此方案的地图已全部完成。':
            !done.size && plans.length?'其他方案的完工记录已单独保留。':'完成标记只用于当前生成方案。';
        paint();
    }
    function paint() {
        if (!data || !deck.clientWidth) return;
        const dpr=window.devicePixelRatio||1;
        step=Math.max(5,Math.min(28,Math.floor((deck.clientWidth-10)/cols),Math.floor(194/rows)));
        const w=step*cols,h=step*rows;
        grid.style.width=w+'px';grid.style.height=h+'px';
        const width=Math.min(8192,Math.round(w*dpr)),height=Math.min(8192,Math.round(h*dpr));
        if (grid.width!==width) grid.width=width;
        if (grid.height!==height) grid.height=height;
        const ctx=grid.getContext('2d');
        ctx.setTransform(width/w,0,0,height/h,0,0);
        ctx.clearRect(0,0,w,h);
        const gap=step>12?2:1;
        for(let i=0;i<count;i++) {
            ctx.fillStyle=done.has(i)?'#5fdaae':'#3c474f';
            ctx.fillRect(i%cols*step,Math.floor(i/cols)*step,step-gap,step-gap);
        }
        const x=selected%cols*step,y=Math.floor(selected/cols)*step;
        ctx.lineWidth=1.5;
        ctx.strokeStyle='#fcfbf2';
        ctx.strokeRect(x+1,y+1,step-gap-2,step-gap-2);
    }
    function updateStock() {
        if (!data) return;
        const {boxes,rows}=stock.plan(data);
        const outstanding=rows.filter(r=>r.missing).sort((a,b)=>b.missing-a.missing);
        $('buildMissing').textContent=outstanding.length+' 种 · '+fmt(boxes)+' 盒';
        const body=$('buildNeeds');
        body.replaceChildren();
        for (const {m,missing,boxes} of outstanding.slice(0,4)) {
            const button=document.createElement('button');
            button.innerHTML=chip(m)+'<span>'+m.name+'</span><span class="push"></span>'+fmt(boxes)+' 盒';
            button.title='缺 '+fmt(missing)+' 个，点击录入库存';
            button.onclick=()=>stock.show(data,m.id);
            body.append(button);
        }
        if (!outstanding.length) body.textContent='已全部备齐';
    }
    function jump(i) {
        if (!data) return;
        select(i);
        viewer.goToTile(1+Math.floor(i/cols),1+i%cols);
    }
    grid.onclick=e=>{
        if (!data || !step) return;
        const x=Math.floor(e.offsetX/step),y=Math.floor(e.offsetY/step);
        if (x>=0 && x<cols && y>=0 && y<rows) jump(y*cols+x);
    };
    $('buildLocate').onclick=()=>jump(selected);
    $('markBuilt').onclick=()=>{
        if (!data) return;
        if (!plans.some(item=>item.key===key) && plans.length>=12) {
            notify('本工程已有 12 套施工记录，清空一套完工标记后可记录新方案。');
            return;
        }
        if (done.has(selected)) done.delete(selected);
        else done.add(selected);
        record();changed();
        viewer.marks($('showBuilt').checked?done:null);
        refresh();
    };
    $('showBuilt').onchange=()=>viewer.marks($('showBuilt').checked?done:null);
    $('nextUnbuilt').onclick=()=>{
        const i=nextUnbuilt(count,done,selected);
        if (i>=0) jump(i);
    };
    $('openStock').onclick=()=>data&&stock.show(data);
    new ResizeObserver(paint).observe(deck);
    return {load,open,close,updateStock,select,session:()=>plans};
}
