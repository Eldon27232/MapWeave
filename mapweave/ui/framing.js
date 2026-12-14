// SPDX-License-Identifier: GPL-3.0-only
import {canvasSize, clamp, factor, fitFrame, fmt, MAX_EDGE, moveFrame, neutral,
    originalFrame, readFrame, readTone, recipe, wallInfo, wallSize, zoomFrame} from './model.js';
import {applyTone} from './color.js';

const $ = id => document.getElementById(id);
const round = n => +n.toFixed(3);
const activate = (node,on) => {
    node.classList.toggle('active',on);
    node.setAttribute('aria-pressed',on);
};
const setSlider = node => node.style.setProperty('--progress',100*(+node.value-node.min)/(node.max-node.min)+'%');

export function setupFraming({onChange, setMode, notify}) {
    const area=$('frameArea'), canvas=$('frameCanvas'), ctx=canvas.getContext('2d',{willReadFrequently:true});
    let source, frame, tone, unit, mode, active=false, guides=0, raw=false, drag;
    let renderId=0, layout, lastEdit, lastTime;
    const back=[],forward=[];
    const snapshot=()=>({frame:{...frame},tone:{...tone},unit});
    const current=()=>source ? recipe(source,frame,tone) : {};

    function load(input,config,saved={}) {
        const next=readFrame(config.frame,input), colors=readTone(config.tone);
        source=input;frame=next;tone=colors;mode=config.mode;
        unit=saved.unit==='tile' ? 'tile' : 'pixel';
        if (unit==='tile') {
            const {cols,rows}=wallInfo(frame.width,frame.height,mode);
            const [w,h]=wallSize(cols,rows,mode);
            if (frame.width!==w || frame.height!==h) unit='pixel';
        }
        guides=[0,1,2].includes(saved.guides) ? saved.guides : 0;
        back.length=forward.length=0;
        raw=false;drag=null;lastEdit=null;
        $('frameError').textContent='';
        refresh();
    }
    function session() {return {unit,guides}}
    function begin(group) {
        const now=performance.now();
        if (!group || lastEdit!==group || now-lastTime>420) {
            back.push(snapshot());
            if (back.length>50) back.shift();
        }
        forward.length=0;
        lastEdit=group;lastTime=now;
    }
    function undo(redo=false) {
        const a=redo?forward:back,b=redo?back:forward;
        if (!a.length) return;
        b.push(snapshot());
        ({frame,tone,unit}=a.pop());
        lastEdit=null;
        changed();
    }
    function changed() {
        $('frameError').textContent='';
        refresh();
        onChange();
    }
    function updateMode(value) {
        if (!source || value===mode) return;
        const prev=wallInfo(frame.width,frame.height,mode);
        mode=value;
        if (unit==='tile') {
            const [w,h]=wallSize(prev.cols,prev.rows,mode);
            if (canvasSize(w,h)) resize(w,h);
            else {
                unit='pixel';
                notify('原张数在新模式下超过尺寸上限，已保留目标像素数');
            }
        }
        // A history item created with a different group size may map a
        // tile count to different physical pixels. Keep pixel-space undos.
        if (unit==='tile' || [...back,...forward].some(s=>s.unit==='tile')) {
            back.length=forward.length=0;lastEdit=null;
        }
        refresh();
    }
    function refresh() {
        if (!source) return;
        const {width,height,x,y,w,h,filter}=frame;
        const info=wallInfo(width,height,mode), tiles=unit==='tile';
        $('undoFrame').disabled=!back.length;
        $('redoFrame').disabled=!forward.length;
        $('frameMode').value=mode;
        $('frameFilter').value=filter;
        $('fwLabel').textContent=tiles?'列':'宽';
        $('fhLabel').textContent=tiles?'行':'高';
        $('frameW').max=$('frameH').max=tiles?MAX_EDGE*factor(mode)/128:MAX_EDGE;
        $('frameW').value=tiles?info.cols:width;
        $('frameH').value=tiles?info.rows:height;
        $('frameX').value=round(x);$('frameY').value=round(y);
        $('cropW').value=round(w);$('cropH').value=round(h);
        $('frameSource').textContent='源图 '+source.w+' × '+source.h+' px · 等比取景';
        for (const b of $('frameUnit').children) activate(b,b.dataset.unit===unit);
        for (const b of $('frameFit').children) {
            const expected=fitFrame(source,width,height,b.dataset.fit);
            const same=Math.abs(w-expected.w)<1e-6;
            const equal=Math.abs(source.w*height-source.h*width)<1e-6;
            activate(b,same && (!equal || b.dataset.fit==='cover'));
        }
        const wall=(m,info)=>m+'　'+info.cols+' × '+info.rows+' 张　·　'+fmt(info.count)+' 张地图';
        $('wallInfo').textContent=width+' × '+height+' px → '+info.x+' × '+info.z+' 格\n'+
            (mode==='both'?wall('1:4',info)+'\n'+wall('1:1',wallInfo(width,height,'1:1')):wall(mode,info))+
            (info.dx || info.dz?'\n未覆盖：'+[info.dx?'最右 '+info.dx+' 格':'',info.dz?'最下 '+info.dz+' 格':''].filter(Boolean).join('、'):'');
        $('frameLegend').textContent=(mode==='both'?'1:4':mode)+'　'+info.cols+' 列 × '+info.rows+' 行　·　'+fmt(info.count)+' 张';
        $('frameScale').textContent='取景 '+round(w)+' × '+round(h)+' px　·　'+round(100*width/w)+'%';
        $('exposure').value=tone.exposure;
        $('contrast').value=tone.contrast*100;
        $('saturation').value=tone.saturation*100;
        $('evLabel').textContent=(tone.exposure>0?'+':'')+tone.exposure.toFixed(2);
        $('contrastLabel').textContent=$('contrast').value+'%';
        $('saturationLabel').textContent=$('saturation').value+'%';
        for (const id of Object.keys(neutral)) setSlider($(id));
        $('guides').lastChild.textContent=['地图线','三分线','无线框'][guides];
        activate($('showRaw'),raw);
        schedule();
    }
    function schedule() {
        if (active && source && !renderId) renderId=requestAnimationFrame(draw);
    }
    function draw() {
        renderId=0;
        if (!active || !source || !canvas.clientWidth || !canvas.clientHeight) return;
        const {width,height,x,y,w,h}=frame;
        const dpr=window.devicePixelRatio||1,vw=canvas.clientWidth,vh=canvas.clientHeight;
        const nativeW=Math.round(vw*dpr),nativeH=Math.round(vh*dpr);
        if (canvas.width!==nativeW) canvas.width=nativeW;
        if (canvas.height!==nativeH) canvas.height=nativeH;
        const zoom=Math.max(.000001,Math.min((vw-94)/width,(vh-130)/height));
        const W=zoom*width,H=zoom*height;
        const X=(vw-W)/2,Y=(vh-H)/2;
        const sx=W/w,sy=H/h;
        layout={X,Y,W,H,sx,sy};
        ctx.setTransform(dpr,0,0,dpr,0,0);
        ctx.clearRect(0,0,vw,vh);
        ctx.imageSmoothingEnabled=frame.filter!=='nearest';
        ctx.imageSmoothingQuality='medium';
        const a=X-x*sx,b=Y-y*sy;
        // Clip before drawing. Very tight crops must not produce enormous
        // temporary bitmaps, nor huge coordinates at the raster boundary.
        const u0=clamp(Math.floor(-a/sx)-1,0,source.w),v0=clamp(Math.floor(-b/sy)-1,0,source.h);
        const u1=clamp(Math.ceil((vw-a)/sx)+1,0,source.w),v1=clamp(Math.ceil((vh-b)/sy)+1,0,source.h);
        ctx.drawImage(source.image,u0,v0,u1-u0,v1-v0,a+u0*sx,b+v0*sy,(u1-u0)*sx,(v1-v0)*sy);
        const x0=Math.floor(X*dpr),y0=Math.floor(Y*dpr);
        const pic=ctx.getImageData(x0,y0,Math.ceil((X+W)*dpr)-x0,Math.ceil((Y+H)*dpr)-y0);
        applyTone(pic.data,raw?neutral:tone);
        ctx.putImageData(pic,x0,y0);
        ctx.fillStyle='rgba(8,12,17,.78)';
        ctx.beginPath();ctx.rect(0,0,vw,vh);ctx.rect(X,Y,W,H);ctx.fill('evenodd');
        ctx.save();
        ctx.beginPath();ctx.rect(X,Y,W,H);ctx.clip();
        if (guides!==2) {
            const step=zoom*128/factor(mode);
            const dx=guides===0?step*Math.max(1,Math.ceil(6/step)):W/3;
            const dy=guides===0?dx:H/3;
            ctx.beginPath();
            for(let t=dx;t<W-.01;t+=dx) {ctx.moveTo(X+t,Y);ctx.lineTo(X+t,Y+H)}
            for(let t=dy;t<H-.01;t+=dy) {ctx.moveTo(X,Y+t);ctx.lineTo(X+W,Y+t)}
            ctx.lineWidth=2;ctx.strokeStyle='#06121942';ctx.stroke();
            ctx.lineWidth=1;
            ctx.strokeStyle=guides===0?(step<32?'#ffffff36':'#ffffff68'):'#ffffffba';ctx.stroke();
        }
        ctx.restore();
        ctx.lineWidth=1;ctx.strokeStyle='#fff9';ctx.strokeRect(X,Y,W,H);
        ctx.beginPath();
        for (const i of [0,1]) for(const j of [0,1]) {
            const left=X+i*W,top=Y+j*H;
            ctx.moveTo(left+(1-2*i)*Math.min(W/2,18),top);
            ctx.lineTo(left,top);ctx.lineTo(left,top+(1-2*j)*Math.min(H/2,18));
        }
        ctx.lineWidth=3;ctx.strokeStyle='#83f9cb';ctx.stroke();
    }
    function resize(width,height) {
        const old=frame;
        if (old.width===width && old.height===height) return;
        const contained=fitFrame(source,old.width,old.height,'contain');
        const padded=old.w>source.w+1e-5 || old.h>source.h+1e-5;
        const fit=padded && Math.abs(old.w-contained.w)<1e-5?'contain':'cover';
        const before=fitFrame(source,old.width,old.height,fit);
        const next=fitFrame(source,width,height,fit,old.filter);
        const scale=old.w/before.w;
        const adjusted=zoomFrame(next,source,next.w*scale);
        frame=moveFrame(adjusted,source,old.x+(old.w-adjusted.w)/2,old.y+(old.h-adjusted.h)/2);
    }
    function sizeChange(nextUnit,a,b) {
        const [w,h]=nextUnit==='tile'?wallSize(a,b,mode):[a,b];
        if (![a,b].every(Number.isInteger) || !canvasSize(w,h)) {
            $('frameError').textContent='请使用正整数，目标单边不超过 32,768 px，面积不超过 1 亿像素。';
            refresh();
            return;
        }
        begin();unit=nextUnit;resize(w,h);changed();
    }
    $('frameW').onchange=$('frameH').onchange=()=>sizeChange(unit,+$('frameW').value,+$('frameH').value);
    for (const button of $('frameUnit').children) button.onclick=()=>{
        if (unit===button.dataset.unit) return;
        const info=wallInfo(frame.width,frame.height,mode);
        if (unit==='pixel') sizeChange('tile',info.cols,info.rows);
        else sizeChange('pixel',frame.width,frame.height);
    };
    for (const button of $('wallPresets').children) button.onclick=()=>{
        sizeChange('tile',...button.dataset.wall.split(',').map(Number));
    };
    for (const button of $('frameFit').children) button.onclick=()=>{
        begin();frame=fitFrame(source,frame.width,frame.height,button.dataset.fit,frame.filter);
        changed();
    };
    for(const id of ['frameX','frameY','cropW','cropH']) $(id).onchange=()=>{
        if (!$(id).validity.valid) {refresh();return}
        begin();
        const next=+$(id).value;
        frame=id==='frameX'?moveFrame(frame,source,next,frame.y):
              id==='frameY'?moveFrame(frame,source,frame.x,next):
              zoomFrame(frame,source,id==='cropW'?next:next*frame.width/frame.height);
        changed();
    };
    $('centerFrame').onclick=()=>{
        begin();
        frame=moveFrame(frame,source,(source.w-frame.w)/2,(source.h-frame.h)/2);
        changed();
    };
    $('frameMode').onchange=()=>setMode($('frameMode').value);
    $('frameFilter').onchange=()=>{begin();frame.filter=$('frameFilter').value;changed()};
    $('restoreFrame').onclick=()=>{begin();frame=originalFrame(source);unit='pixel';changed()};
    $('resetTone').onclick=()=>{begin();tone={...neutral};changed()};
    for(const id of Object.keys(neutral)) {
        $(id).oninput=()=>{begin(id);tone[id]=+$(id).value/(id==='exposure'?1:100);changed()};
        $(id).ondblclick=()=>{begin();tone[id]=neutral[id];changed()};
    }
    $('guides').onclick=()=>{guides=(guides+1)%3;refresh()};
    function toggleRaw(next=!raw) {raw=next;activate($('showRaw'),raw);schedule()}
    $('showRaw').onclick=()=>toggleRaw();
    $('undoFrame').onclick=()=>undo();
    $('redoFrame').onclick=()=>undo(true);
    canvas.onwheel=e=>{
        e.preventDefault();
        if (!layout || !active || !source) return;
        const rect=canvas.getBoundingClientRect(),{X,Y,W,H}=layout;
        const u=clamp((e.clientX-rect.left-X)/W,0,1), v=clamp((e.clientY-rect.top-Y)/H,0,1);
        const dy=e.deltaY*(e.deltaMode===1?16:e.deltaMode===2?rect.height:1);
        begin('wheel');
        frame=zoomFrame(frame,source,frame.w*Math.exp(clamp(dy*.0016,-.4,.4)),u,v);
        changed();
    };
    canvas.onpointerdown=e=>{
        if (e.button!==0 || !layout || drag) return;
        drag={id:e.pointerId,x:e.clientX,y:e.clientY,sx:layout.sx,sy:layout.sy,start:frame};
        canvas.setPointerCapture(e.pointerId);
    };
    canvas.onpointermove=e=>{
        if (!drag || drag.id!==e.pointerId) return;
        if (!drag.moved) {begin();drag.moved=true}
        frame=moveFrame(drag.start,source,drag.start.x-(e.clientX-drag.x)/drag.sx,
            drag.start.y-(e.clientY-drag.y)/drag.sy);
        changed();
    };
    canvas.onlostpointercapture=()=>{drag=null};
    canvas.onkeydown=e=>{
        const step=e.shiftKey?10:1;
        const delta={ArrowLeft:[step,0],ArrowRight:[-step,0],ArrowUp:[0,step],ArrowDown:[0,-step]}[e.key];
        if (!delta) return;
        e.preventDefault();
        begin('keyboard');
        frame=moveFrame(frame,source,frame.x+delta[0],frame.y+delta[1]);changed();
    };
    new ResizeObserver(schedule).observe(area);
    function visible(on) {
        area.hidden=$('frameNav').hidden=!on;
        active=on;
        if (on) refresh();
        else if (raw) toggleRaw(false);
    }
    return {load,visible,updateMode,current,session,undo,toggleRaw,
        size:()=>frame?[frame.width,frame.height]:null};
}
