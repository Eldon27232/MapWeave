// SPDX-License-Identifier: GPL-3.0-only
import {Columns} from './columns.js';
import {hex} from './color.js';
import {factor,shadowTag,usesShadow} from './model.js';
import {blocks,competingEffects,difference,equalTargets,lensArea,lensPalette,lensPatch,spotDelta,viewValue} from './lens.js';

const $=id=>document.getElementById(id);
const tick=()=>new Promise(r=>requestAnimationFrame(r));
const fixed=(v,n)=>Number.isFinite(v)?v.toFixed(n):'—';
const names={0:'近看 ΔL',rough:'跨度 > 20',1:'原尺寸',2:'2 × 2',4:'4 × 4',8:'8 × 8',16:'16 × 16'};
function quality(report) {
    const options=usesShadow(report)?{high:'高质',fast:'快速',ultra:'超高'}:{high:'高质量',fast:'快速',ultra:'超高保真'};
    return report.mode+' '+(report.mode==='1:1'?'标准':options[report.quality]||'')+shadowTag(report);
}
const value=(v,block)=>fixed(v,block==='rough'?1:block===0?2:3)+(block==='rough' && v!==null?'%':'');

function tradeoff(a,b) {
    const effect=competingEffects(a,b);
    if (!effect) return '';
    const costs=[];
    if (effect.reversal && effect.reversal===effect.chromatic)
        costs.push(names[effect.reversal]+' 色差和色偏更高');
    else {
        if (effect.reversal) costs.push(names[effect.reversal]+' 色差更高');
        if (effect.chromatic) costs.push(names[effect.chromatic]+' 色偏 RMS 更高');
    }
    if (effect.rough) costs.push('组内明暗反差更强');
    return '全图对比：'+effect.better+' 逐点平均色差更低，但'+(/^[0-9]/.test(costs[0])?' ':'')+costs.join('，')+'。';
}

// Both runs use the same source-space framing, including edge cells.
// Draw samples as nearest-neighbour swatches, never browser-scaled photos.
function display(canvas,patch,area) {
    const dpr=window.devicePixelRatio||1;
    const w=Math.round(canvas.clientWidth*dpr),h=Math.round(canvas.clientHeight*dpr);
    if (!w || !h) return;
    if (canvas.width!==w) canvas.width=w;
    if (canvas.height!==h) canvas.height=h;
    const ctx=canvas.getContext('2d');
    ctx.clearRect(0,0,w,h);
    if (!patch) return;
    const src=document.createElement('canvas');
    src.width=patch.width;src.height=patch.height;
    src.getContext('2d').putImageData(new ImageData(patch.pixels,patch.width,patch.height),0,0);
    const s=Math.min(w/patch.width,h/patch.height),x=(w-s*patch.width)/2,y=(h-s*patch.height)/2;
    ctx.imageSmoothingEnabled=false;
    ctx.drawImage(src,x,y,s*patch.width,s*patch.height);
    const unit=s*patch.size;
    const left=x+area.col*unit,top=y+area.row*unit;
    ctx.lineWidth=2.4*dpr;ctx.strokeStyle='#07131aa8';ctx.strokeRect(left,top,unit,unit);
    ctx.lineWidth=dpr;ctx.strokeStyle='#fbffff';ctx.strokeRect(left,top,unit,unit);
}

export function setupScales({palette,codes,image,read}) {
    const panel=$('rangeCheck'),rows=$('rangeRows'),metric=$('rangeMetric'),select=$('rangeRef');
    const figures=Array.from($('rangeSamples').children);
    // Memoize booleans only. Both cache keys are weak: no retention of
    // previous input images, map data, targets or expired document URLs.
    const matches=new WeakMap();
    let data,target,options,prior,previous,colors,point,patches,area;
    let block=0,serial=0,revision=0,timer=0;
    const active=()=>data && panel.open;
    function mark() {
        for (const node of rows.querySelectorAll('button'))
            node.setAttribute('aria-pressed',Number(node.dataset.scale)===block);
    }
    function stats(message='') {
        const a=prior?.report,b=data.report;
        $('rangeBefore').hidden=!a;
        $('rangeB').textContent=(a?'B ':'本次 ')+quality(b);
        const warn=$('rangeNotice');
        if (!message && (!b.color_error?.views || (a && !a.color_error?.views)))
            message='旧报告缺少部分全图统计，以「—」表示。';
        warn.hidden=!message;warn.textContent=message;
        const tip=$('rangeTradeoff');
        tip.textContent=tradeoff(a,b);tip.hidden=!tip.textContent;
        rows.replaceChildren();
        rows.classList.toggle('comparing',!!a);
        function line(tag,values) {
            const row=document.createElement(tag);
            for (const text of values) {
                const span=document.createElement('span');span.textContent=text;
                row.append(span);
            }
            rows.append(row);
            return row;
        }
        line('div',a?['尺度','A','B','B − A']:['尺度','本次']);
        for (const size of [0,'rough',...blocks]) {
            const left=viewValue(a,size,metric.value),right=viewValue(b,size,metric.value);
            const digits=size==='rough'?1:size===0?2:3;
            const d=difference(left,right,digits);
            const delta=d===null?'—':(d>0?'+':'')+fixed(d,digits);
            const row=line('button',a?[names[size],value(left,size),value(right,size),delta]:[names[size],value(right,size)]);
            row.dataset.scale=size==='rough'?0:size;
            if (size==='rough') row.title='一组内亮度跨度大于 20 的占比，差值以百分点计';
            else if (!size) row.title='每组地图色码最大与最小亮度之差的全图平均';
            else row.title='按 '+names[size]+' 检查所选区域';
            if (a && d) row.lastElementChild.className=d>0?'higher':'lower';
        }
        mark();
    }
    function paint() {
        if (!active() || !patches) return;
        const paired=!!prior;
        for (const [i,figure] of figures.entries()) {
            if (figure.hidden) continue;
            const patch=patches[i];
            display(figure.firstElementChild,patch,area);
            const caption=figure.lastElementChild;
            const label=paired?(i===1?'A ':'B '):'本次 ';
            let text='目标';
            if (i && !patch) text=label+'无逐格缓存';
            else if (i && !block) text=label+'ΔL '+fixed(patch.span,2);
            else if (i) {
                const kind=metric.value,delta=spotDelta(patches[0],patch,kind);
                const name={mean:'ΔE',ab:'Δab',light:'ΔL'}[kind];
                const sign=kind==='light' && delta>=.0005?'+':'';
                text=label+name+' '+sign+fixed(delta,3);
            }
            caption.textContent=text;
            if (!block || !patch) continue;
            const at=(area.row*patch.width+area.col)*4;
            const code=hex(patch.pixels.subarray(at,at+3));
            const color=document.createElement('span'),swatch=document.createElement('i');
            color.className='rangeColor';swatch.style.background=code;
            color.append(swatch,code);
            color.title='所选区域的线性均色，显示为 8 位 sRGB。差值按取整前的颜色计算。';
            caption.append(color);
        }
    }
    async function sample(seq) {
        const alive=()=>seq===revision && active();
        if (!alive() || !point) return;
        const box=lensArea(...data.report.original,point.x,point.y,block);
        const fromMap=async(report,reader)=>{
            const k=factor(report.mode);
            const bytes=await reader(box.x*k,box.y*k+1,box.w*k,box.h*k,alive);
            if (alive() && bytes) return lensPatch(box,bytes,k,colors);
        };
        try {
            colors??=lensPalette(palette);
            const ref=lensPatch(box,read(target,box.x,box.y,box.w,box.h));
            const current=await fromMap(data.report,codes).catch(()=>null);
            if (!alive()) return;
            let other=null;
            if (prior) {
                await tick();if (!alive()) return;
                other=await fromMap(prior.report,previous.codes.bind(previous)).catch(()=>null);
            }
            if (!alive()) return;
            area=box;patches=[ref,other,current];
            paint();
        } catch {
            if (alive()) {
                patches=null;
                for (const figure of figures) {
                    figure.firstElementChild.width=0;
                    figure.lastElementChild.textContent='—';
                }
                $('rangeScale').textContent='局部读取失败';
            }
        } finally {
            if (alive()) $('rangeSamples').setAttribute('aria-busy','false');
        }
    }
    function schedule(delay=0) {
        if (!active() || !point) return;
        const seq=++revision;
        clearTimeout(timer);
        patches=null;
        $('rangeScale').textContent=block===0?'近看 · 色码':block===1?'原尺寸 · 逐点':names[block]+' · 区域均色';
        $('rangeCoords').textContent='X '+point.x+'　Y '+point.y;
        $('rangeSamples').setAttribute('aria-busy','true');
        timer=setTimeout(()=>sample(seq),delay);
    }
    function stop() {
        ++serial;++revision;clearTimeout(timer);
        previous?.close();
        previous=prior=patches=null;
        for (const figure of figures) figure.firstElementChild.width=0;
    }
    async function compare() {
        stop();
        if (!active()) return;
        const seq=serial,candidate=options[+select.value];
        const alive=()=>active() && seq===serial;
        stats(candidate?'正在核对目标像素…':'');
        schedule();
        if (!candidate) return;
        try {
            if (!matches.has(data.report)) matches.set(data.report,new WeakMap());
            const cache=matches.get(data.report);
            let same=cache.get(candidate.report);
            if (same===undefined) {
                const ref=await image(candidate.url+'original.png',...data.report.original);
                if (!alive()) return;
                same=await equalTargets(target,ref,read,alive,tick);
                if (!alive()) return;
                cache.set(candidate.report,same);
            }
            if (!same) {
                stats('目标像素不同，不比较两次色差。仅显示本次。');
                return;
            }
            prior=candidate;
            previous=new Columns(prior);
            stats();schedule();
        } catch {
            if (alive()) stats('无法核对参照目标。仅显示本次。');
        }
    }
    function close() {
        stop();
        panel.open=false;panel.hidden=true;
        data=target=options=point=null;
    }
    function load(result,references,img) {
        data=result;target=img;options=references;
        select.replaceChildren();
        // A previous dual run has two candidates. Prefer a like-for-like
        // comparison, else its main (last, 1:4) result over the 1:1 control.
        let preferred=references.findIndex(r=>r.previous && r.report.mode===data.report.mode);
        if (preferred<0) preferred=references.findLastIndex(r=>r.previous);
        for (const [i,ref] of references.entries()) {
            const label=(ref.previous?'上次 ':'同批 ')+quality(ref.report);
            select.add(new Option(label,String(i)));
        }
        select.add(new Option('不对比','none'));
        select.value=references.length?String(Math.max(0,preferred)):'none';
        $('rangeA').hidden=!references.length;
        panel.hidden=false;
    }
    function prefer(index) {
        if (!options?.[index] || +select.value===index) return;
        select.value=String(index);
        if (active()) compare();
    }
    function move(x,y,lock) {
        point={x,y};
        schedule(lock?0:85);
    }
    panel.ontoggle=()=>{
        if (!active()) {stop();return}
        compare();
        requestAnimationFrame(()=>{
            if (!active()) return;
            const area=$('proofPanel');
            area.scrollTop+=panel.getBoundingClientRect().top-area.getBoundingClientRect().top-10;
        });
    };
    rows.onclick=e=>{
        const button=e.target.closest('button[data-scale]');
        if (!button) return;
        block=Number(button.dataset.scale);
        mark();schedule();
    };
    select.onchange=compare;
    metric.onchange=()=>{
        if (!active()) return;
        stats($('rangeNotice').textContent);
        paint();
    };
    new ResizeObserver(paint).observe($('rangeSamples'));
    return {load,move,close,prefer};
}
