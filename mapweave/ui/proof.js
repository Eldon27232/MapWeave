// SPDX-License-Identifier: GPL-3.0-only
import {clamp, factor, fmt, shadowTag, usesShadow} from './model.js';
import {setupScales} from './scales.js';
import {gamut, allowedCodes, scanTile} from './gamut.js';
import {hex, lightness, histogram, percentile, quantize, sampleError, heatLut} from './color.js';

const $ = id => document.getElementById(id);
const tick=()=>new Promise(r=>requestAnimationFrame(r));
const number=n=>Number.isFinite(n)?n.toFixed(2):'—';
const signed=n=>(n>.0049?'+':'')+number(n);
const scaleCanvas=(canvas,dpr)=>{
    const w=Math.round(canvas.clientWidth*dpr),h=Math.round(canvas.clientHeight*dpr);
    if (w!==canvas.width) canvas.width=w;
    if (h!==canvas.height) canvas.height=h;
    const ctx=canvas.getContext('2d');
    ctx.setTransform(dpr,0,0,dpr,0,0);
    ctx.clearRect(0,0,w/dpr,h/dpr);
    return ctx;
};
async function image(url,w,h) {
    const img=new Image();
    img.src=url;
    await img.decode();
    if (img.naturalWidth!==w || img.naturalHeight!==h) throw Error('校色文件与目标画幅不符');
    return img;
}
function sampler() {
    const canvas=document.createElement('canvas');
    const ctx=canvas.getContext('2d',{willReadFrequently:true});
    return (img,x,y,w=1,h=1)=>{
        if (canvas.width<w) canvas.width=w;
        if (canvas.height<h) canvas.height=h;
        ctx.drawImage(img,x,y,w,h,0,0,w,h);
        return ctx.getImageData(0,0,w,h).data;
    };
}

// Keep just one byte per input pixel. The optional compatibility path uses
// map RGB in strips, never rounded 8-bit mixed.png, for pre-0.8 examples.
async function errorField(data,target,alive) {
    const {report:r,url}=data,[w,h]=r.original,k=factor(r.mode);
    const legacy=!r.color_error, scale=legacy?k:1;
    const img=await image(url+(legacy?'map':'error')+'.png',w*scale,h*scale);
    if (!alive()) return;
    const out=new Uint8Array(w*h),read=sampler();
    let next=performance.now()+12,max=-1,at=0;
    for(let row=0;row<h;row+=128) for(let col=0;col<w;col+=1024) {
        const a=Math.min(1024,w-col),b=Math.min(128,h-row);
        const tile=read(img,col*scale,row*scale,a*scale,b*scale);
        const source=legacy?read(target,col,row,a,b):null;
        for(let y=0;y<b;y++) for(let x=0;x<a;x++) {
            const i=(y+row)*w+col+x,p=(y*a+x)*4;
            if (!legacy) {out[i]=tile[p];continue}
            const group=[];
            for(let dz=0;dz<k;dz++) for(let dx=0;dx<k;dx++) {
                const index=((y*k+dz)*a*k+x*k+dx)*4;
                group.push(tile.subarray(index,index+3));
            }
            const {delta}=sampleError(source.subarray(p,p+3),group);
            out[i]=quantize(delta);
            if (delta>max) {max=delta;at=i}
        }
        if (performance.now()>next) {
            await tick();if(!alive())return;
            next=performance.now()+12;
        }
    }
    const bins=histogram(out);
    const stats=r.color_error ?? {mean:r.mean_oklab_distance_x100,p95:percentile(bins,out.length,.95),
        max,worst:[at%w,Math.floor(at/w)],legacy:true};
    return {out,bins,stats};
}

// Tint only the visible pages. Native 3x3 jobs can exceed 33 million map
// pixels, so avoid a second copy of the physical map for a target-size mask.
function maskRenderer(bytes,w,h) {
    let key=-1,table,mask;
    const tiles=new Map(),side=768;
    function tile(x,y) {
        const id=y*w+x;
        const hit=tiles.get(id);
        if (hit) {
            tiles.delete(id);tiles.set(id,hit);
            if (hit.key===key && hit.mask===mask) return hit.layer;
        }
        const width=Math.min(side,w-x),height=Math.min(side,h-y);
        const layer=hit?.layer ?? document.createElement('canvas');
        if (!hit) {layer.width=width;layer.height=height}
        const ctx=layer.getContext('2d'),pixels=hit?.pixels ?? ctx.createImageData(width,height);
        const rgba=new Uint32Array(pixels.data.buffer);
        for(let j=0;j<height;j++) {
            let i=(y+j)*w+x,n=j*width;
            if (mask) for(let k=0;k<width;k++,i++)
                rgba[n++]=mask[i>>3]&(1<<(i&7)) ? table[bytes[i]] : 0;
            else for(let k=0;k<width;k++) rgba[n++]=table[bytes[i++]];
        }
        ctx.putImageData(pixels,0,0);
        tiles.set(id,{layer,pixels,key,mask});
        if (tiles.size>16) {
            const oldest=tiles.keys().next().value;
            tiles.get(oldest).layer.width=0;
            tiles.delete(oldest);
        }
        return layer;
    }
    return (ctx,{x,y,s,clip},threshold,alpha,selected)=>{
        mask=selected;
        if (threshold!==key) {
            key=threshold;
            table=new Uint32Array(heatLut(threshold).palette.buffer);

        }
        const left=Math.max(0,Math.floor((clip.x-x)/s/side)*side);
        const top=Math.max(0,Math.floor((clip.y-y)/s/side)*side);
        const right=Math.min(w,(clip.x+clip.w-x)/s),bottom=Math.min(h,(clip.y+clip.h-y)/s);
        ctx.globalAlpha=alpha;
        for(let j=top;j<bottom;j+=side) for(let i=left;i<right;i+=side) {
            const img=tile(i,j);
            ctx.drawImage(img,x+i*s,y+j*s,img.width*s,img.height*s);
        }
    };
}

export function setupProof({columnsAt,codes,locate,notify,palette,materials}) {
    const scales=setupScales({palette,codes,image,read:sampler()});
    const onlyOutside=$('onlyOutside');
    const rgb=c=>palette[c].slice(1).match(/../g).map(v=>parseInt(v,16));
    const all=gamut(Object.keys(palette).map(rgb));
    let hull,minLight,external,scan=0,selectedBlock;
    const selected=()=>layout==='heat' && onlyOutside.checked && external;
    const area=$('proofArea'),canvas=$('proofCanvas'),marks=$('proofMarks'),left=$('proofLeft');
    const threshold=$('threshold'),alpha=$('heatAlpha'),bars=$('histogram'),read=sampler();
    const pair=[...$('colorPair').children];
    let token=0,refToken=0,active=false,data,target,mixed,reference,alternates,field,mask;
    let w,h,cx,cy,zoom,fit,fitMode=true,layout='pair',orientation,panes=[],raw=false,drag;
    let point,pinned=false,render=0,marker=0,inspectTimer,inspectFrame,hover;
    const isReady=()=>active && target && mixed;
    const cutoff=()=>Math.round(+threshold.value*20);
    const status=(msg='')=>{
        $('proofStatus').hidden=!msg;
        $('proofStatus').textContent=msg;
    };
    function schedule() {
        if (active && !render) render=requestAnimationFrame(draw);
    }
    function controls() {
        const heat=layout==='heat';
        for (const b of $('proofViews').children) {
            b.classList.toggle('active',b.dataset.proof===layout);
            b.setAttribute('aria-pressed',b.dataset.proof===layout);
        }
        $('proofSwap').hidden=layout!=='pair';
        $('proofReference').hidden=layout!=='pair'||left.options.length<2;
        $('gamutRow').hidden=!hull;
        onlyOutside.disabled=!field;
        $('pctName').textContent=selected()?'域外且达标':'阈值以上';
        $('toggleHeat').lastChild.textContent=heat?'关闭热图':'显示热图';
        $('proofOriginal').classList.toggle('active',raw);
        $('proofOriginal').setAttribute('aria-pressed',raw);
        $('alphaRow').hidden=!heat;
        $('worst').disabled=!field;
        for (const el of [threshold,alpha,$('toggleHeat'),document.querySelector('[data-proof="heat"]')]) el.disabled=!field;
        $('toMap').disabled=$('to3d').disabled=!point;
        for (const el of [threshold,alpha]) el.style.setProperty('--progress',100*(el.value-el.min)/(el.max-el.min)+'%');
        $('thresholdLabel').textContent=number(+threshold.value);
        $('alphaLabel').textContent=alpha.value+'%';
        const scale=$('heatScale');
        scale.firstElementChild.textContent=number(+threshold.value);
        scale.lastElementChild.textContent=number(heatLut(cutoff()).end/20)+'+';
    }
    function updateStats() {
        if (!field) return;
        const {stats}=field,bins=selected()?.bins||field.bins;
        const n=bins.subarray(cutoff()).reduce((a,b)=>a+b,0);
        $('errorMean').textContent=number(stats.mean);
        $('errorP95').textContent=(stats.legacy?'≈':'')+number(stats.p95);
        $('errorPct').textContent=number(100*n/(w*h))+'%';
        $('errorPct').title=(selected()?'域外且不低于阈值：':'不低于阈值：')+'约 '+fmt(n)+' / '+fmt(w*h)+' 个目标像素';
        $('worstValue').textContent=number(stats.max);
        $('proofExtra').textContent=stats.legacy?'旧版预览：P95 取自 0.05 分档。':
            'P50 '+number(stats.p50)+'　P90 '+number(stats.p90)+'　P99 '+number(stats.p99)+
            '\n亮度 RMS '+number(stats.rms_lightness)+'　彩度 RMS · C '+number(stats.rms_chroma);
        if (Number.isFinite(stats.min_palette_lightness)) $('proofExtra').textContent+=
            '\n最低单色亮度 L '+number(100*stats.min_palette_lightness)+' / 100'+
            '\n更暗的目标像素 '+fmt(stats.below_palette_pixels)+'（'+number(100*stats.below_palette_pixels/(w*h))+'%）';
        const shadow=data.report.shadow_detail;
        if (shadow?.enabled && Number.isFinite(shadow.black_l) && Number.isFinite(shadow.cutoff_l))
            $('proofExtra').textContent+='\n暗部保色 · 黑位 L '+number(100*shadow.black_l)+
                '，L ≥ '+number(100*shadow.cutoff_l)+' 时不提亮。';
        else if (!usesShadow(data.report) && stats.below_palette_pixels>0)
            $('proofExtra').textContent+='\n阴影发灰时，可在「生成」试用「保留暗部色彩」。';
        drawHistogram();
    }
    function drawHistogram() {
        const dpr=window.devicePixelRatio||1;
        const ctx=scaleCanvas(bars,dpr),W=bars.clientWidth,H=bars.clientHeight;
        if (!field || !W || !H) return;
        const bins=field.bins,threshold=cutoff(),{palette}=heatLut(threshold);
        const top=Math.log1p(Math.max(...bins));
        for(let i=0;i<256;i++) {
            const a=Math.round(i*W*dpr/256)/dpr, b=Math.round((i+1)*W*dpr/256)/dpr;
            const v=bins[i] ? Math.max(1,(H-6)*Math.log1p(bins[i])/top):0;
            ctx.fillStyle=i<threshold?'#62717d':hex(palette.subarray(i*4,i*4+3));
            ctx.fillRect(a,H-v,Math.max(1/dpr,b-a),v);
        }
        const x=Math.floor(W*threshold/256)+.5;
        ctx.fillStyle='#ffffff';ctx.fillRect(x,0,1,H);
        ctx.beginPath();ctx.moveTo(x-4,0);ctx.lineTo(x,6);ctx.lineTo(x+4,0);ctx.fill();
    }
    function arrange() {
        const W=canvas.clientWidth,H=canvas.clientHeight;
        const pad=20,gap=14;
        const width=Math.max(1,W-2*pad),height=Math.max(1,H-82);
        const pair=layout==='pair';
        const vertical=orientation ?? (height*w>width*h);
        const a=pair&&!vertical?(width-gap)/2:width;
        const b=pair&&vertical?(height-gap)/2:height;
        fit=Math.max(.000001,Math.min(a/w,b/h));
        if (fitMode) zoom=fit;
        // At an edge (often the worst pixel) retain nearby image context
        // instead of spending three quarters of both panes on empty space.
        const rx=Math.min(w/2,a/(2*zoom)),ry=Math.min(h/2,b/(2*zoom));
        cx=clamp(cx,rx,w-rx);cy=clamp(cy,ry,h-ry);
        const dpr=window.devicePixelRatio||1;
        const align=v=>Math.round(v*dpr)/dpr;
        const box=(x,y)=>({x:align(x+a/2-cx*zoom),y:align(y+b/2-cy*zoom),s:zoom,clip:{x,y,w:a,h:b}});
        panes=[box(pad,19)];
        if (pair) panes.push(box(pad+(vertical?0:a+gap),19+(vertical?b+gap:0)));
        return dpr;
    }
    function draw() {
        render=0;
        if (!isReady()) return;
        const dpr=arrange();
        const ctx=scaleCanvas(canvas,dpr);
        for (let i=0;i<panes.length;i++) {
            const p=panes[i],b=p.clip;
            const leftSide=!i && panes.length===2;
            const src=raw?target:leftSide?(reference||target):mixed;
            ctx.save();
            ctx.beginPath();ctx.rect(b.x,b.y,b.w,b.h);ctx.clip();
            const x=Math.max(0,Math.floor((b.x-p.x)/zoom)-1),y=Math.max(0,Math.floor((b.y-p.y)/zoom)-1);
            const a=Math.min(w,Math.ceil((b.x+b.w-p.x)/zoom)+1)-x;
            const c=Math.min(h,Math.ceil((b.y+b.h-p.y)/zoom)+1)-y;
            ctx.imageSmoothingEnabled=zoom*dpr<.999999;ctx.imageSmoothingQuality='medium';
            const heat=layout==='heat' && mask && !raw;
            if (heat) {
                ctx.fillStyle='#10151b';ctx.fillRect(p.x+zoom*x,p.y+zoom*y,a*zoom,c*zoom);
                ctx.globalAlpha=.62;
            }
            ctx.drawImage(src,x,y,a,c,p.x+zoom*x,p.y+zoom*y,a*zoom,c*zoom);
            if (heat) mask(ctx,p,cutoff(),alpha.value/100,selected()?.mask);
            ctx.restore();
        }
        $('proofZoom').textContent=+(zoom*dpr*100).toFixed(zoom*dpr<1?1:0)+'%';
        drawMarks();drawHistogram();
    }
    function drawMarks() {
        marker=0;
        if (!isReady()) return;
        const ctx=scaleCanvas(marks,window.devicePixelRatio||1);
        for(let i=0;i<panes.length;i++) {
            const p=panes[i],b=p.clip;
            ctx.save();ctx.beginPath();ctx.rect(b.x,b.y,b.w,b.h);ctx.clip();
            const label=raw?'目标图':panes.length===2&&!i?left.selectedOptions[0].text:
                layout==='heat'?(selected()?'色域外':'色差图')+'　≥ '+number(+threshold.value):data.report.mode+'　线性混色'+shadowTag(data.report);
            let x=Math.max(b.x,p.x)+10,y=Math.max(b.y,p.y)+10;
            ctx.font='12px "Segoe UI", "Microsoft YaHei UI", sans-serif';
            const width=ctx.measureText(label).width+20;
            if (point && p.x+point.x*zoom<x+width+15 && p.y+point.y*zoom<y+41) x=b.x+b.w-width-10;
            ctx.fillStyle='#0b1018d9';ctx.beginPath();
            ctx.roundRect(x,y,width,26,5);ctx.fill();
            ctx.fillStyle='#edf4f4';ctx.fillText(label,x+10,y+17);
            if (point) {
                const u=p.x+(point.x+.5)*zoom,v=p.y+(point.y+.5)*zoom,d=Math.max(5,zoom/2);
                ctx.beginPath();ctx.rect(u-d,v-d,2*d,2*d);
                ctx.moveTo(u-d-10,v);ctx.lineTo(u-d-2,v);ctx.moveTo(u+d+2,v);ctx.lineTo(u+d+10,v);
                ctx.moveTo(u,v-d-10);ctx.lineTo(u,v-d-2);ctx.moveTo(u,v+d+2);ctx.lineTo(u,v+d+10);
                ctx.lineWidth=3;ctx.strokeStyle='#08131be6';ctx.stroke();
                ctx.lineWidth=1.4;ctx.strokeStyle=pinned?'#8bfbd6':'#fff';ctx.stroke();
            }
            ctx.restore();
        }
    }
    function showBlocks(values) {
        const k=factor(data.report.mode),grid=$('recipeGrid');
        const select=id=>{
            selectedBlock=id;
            for(const [i,btn] of Array.from(grid.children).entries()) btn.setAttribute('aria-pressed',i===id);
            const cell=values[id];
            $('sampleBlock').textContent=cell.name+' · 色码 '+cell.code;
            const y=cell.depth>1?(cell.y+1-cell.depth)+'…'+cell.y:cell.y;
            $('sampleCoords').textContent='X '+cell.x+'　Y '+y+'　Z '+cell.z;
        };
        grid.replaceChildren();
        grid.style.gridTemplateColumns='repeat('+k+',1fr)';
        for (const [i,cell] of values.entries()) {
            const btn=document.createElement('button');
            btn.title=cell.name+' · '+hex(cell.rgb)+' · X '+cell.x+' Z '+cell.z;
            btn.setAttribute('aria-label',btn.title);
            btn.style.background=palette[cell.code];
            btn.onclick=()=>{
                pinned=true;$('probeHint').textContent='已锁定 · 再点解锁';
                select(i);drawMarks();
            };
            grid.append(btn);
        }
        select(Math.floor(k/2)*(k+1));
        $('recipe').hidden=false;
    }
    function diagnose(a,b) {
        const el=$('gamutNote');
        el.hidden=!hull;
        if (!hull) return;
        const outside=hull.outside(a[0],a[1],a[2]);
        el.classList.toggle('outside',outside);
        if (!outside) {
            el.textContent='线性混色范围内 · '+
                (data.report.mode==='1:1'?'单格只能选一种颜色':'仍受方块数与地形限制');
            return;
        }
        const limit=!all.outside(a[0],a[1],a[2])?'可尝试放宽材料或限高':
            lightness(a)+2e-7>=minLight?'全色盘也无法精确混合':
            usesShadow(data.report)?'暗于可用单色，已启用暗部保色':'暗于可用单色，可试「保留暗部色彩」';
        el.textContent='线性混色范围外 · '+(hex(a)===hex(b)?'取整后恰好同码':limit);
    }
    async function filterOutside() {
        const serial=++scan;
        if (!onlyOutside.checked) {
            if (!external) $('gamutTotal').textContent='';
            controls();updateStats();schedule();return;
        }
        setLayout('heat');
        if (external) return;
        const mask=new Uint8Array(Math.ceil(w*h/8)), bins=new Uint32Array(256);
        const alive=()=>serial===scan && active;
        let count=0,next=0;
        try {
            for (let y=0;y<h;y+=64) for (let x=0;x<w;x+=1024) {
                if (performance.now()>next) {
                    $('gamutTotal').textContent='分析中 '+Math.floor(100*y/h)+'%';
                    await tick();if (!alive()) return;
                    next=performance.now()+12;
                }
                const a=Math.min(w-x,1024),b=Math.min(h-y,64);
                count+=scanTile(hull,read(target,x,y,a,b),field.out,w,x,y,a,b,mask,bins);
            }
            external={mask,bins};
            $('gamutTotal').textContent='占全图 '+number(100*count/(w*h))+'%';
            $('gamutTotal').title=fmt(count)+' / '+fmt(w*h)+' 个像素在线性混色范围外';
        } catch {
            onlyOutside.checked=false;
            $('gamutTotal').textContent='分析失败';
            notify('无法分析全图色域，仍可逐点检查');
        }
        controls();updateStats();schedule();
    }
    function probe(x,y,lock=false) {
        if (!isReady()) return;
        if (point?.x===x && point.y===y && pinned===lock) return;
        const here=point={x,y};
        pinned=lock;
        scales.move(x,y,lock);
        const a=read(target,x,y),b=read(mixed,x,y);
        [a,b].forEach((rgba,i)=>{
            const color=hex(rgba);
            pair[i].querySelector('b').style.background=color;
            pair[i].querySelector('strong').textContent=color;
        });
        $('probeHint').textContent=pinned?'已锁定 · 再点解锁':'单击锁定';
        $('samplePoint').firstElementChild.textContent='X '+x+'　Y '+y;
        const value=$('samplePoint').lastElementChild;
        const bucket=field?.out[y*w+x];
        value.textContent=bucket===undefined?'…':bucket===255?'Δ ≥ 12.725':'Δ ≈ '+number(bucket/20);
        $('sampleDelta').textContent='读取原生色码…';
        $('recipe').hidden=true;selectedBlock=undefined;
        diagnose(a,b);
        $('toMap').disabled=$('to3d').disabled=false;
        if (!marker) marker=requestAnimationFrame(drawMarks);
        clearTimeout(inspectTimer);
        // Read the exact 1×1, 2×2 or 3×3 group only after the pointer settles.
        inspectTimer=setTimeout(async()=>{
            const cells=await columnsAt(x,y).catch(()=>null);
            if (!active || point!==here) return;
            if (!cells) {
                $('sampleDelta').textContent='无逐格缓存，仅显示近似色差';
                return;
            }
            const {delta,light,chroma}=sampleError(a,cells.map(cell=>cell.rgb));
            showBlocks(cells);
            value.textContent='Δ '+number(delta);
            $('sampleDelta').textContent='亮度 ΔL '+signed(light)+'　彩度 ΔC '+signed(chroma);
        },pinned?0:50);
    }
    function zoomAt(next,dx=0,dy=0) {
        if (!isReady()) return;
        next=clamp(next,Math.min(fit,1)*.2,Math.max(fit*2,96));
        cx+=dx*(1/zoom-1/next);cy+=dy*(1/zoom-1/next);
        zoom=next;fitMode=false;schedule();
    }
    function fitImage() {
        cx=w/2;cy=h/2;fitMode=true;
        if (isReady()) probe(Math.floor(cx),Math.floor(cy));
        schedule();
    }
    function actual() {zoomAt(1/(window.devicePixelRatio||1))}
    function setLayout(next) {
        if (next==='heat' && !field) return;
        layout=next;raw=false;
        controls();updateStats();schedule();
    }
    function toggleRaw(next=!raw) {raw=next;controls();schedule()}
    function adjustThreshold() {
        if (!field) return;
        if (layout!=='heat') setLayout('heat');
        controls();updateStats();schedule();
    }
    function selectReference(options) {
        alternates=options;
        left.replaceChildren(new Option('本次目标图','target'));
        for (const [i,ref] of options.entries()) left.add(new Option(ref.label,String(i)));
    }
    left.onchange=async()=>{
        const n=++refToken;
        const alt=alternates[+left.value];
        if (alt) scales.prefer(+left.value);
        reference=null;setLayout('pair');
        if (!alt) {status();return}
        status('载入对照图…');
        try {
            const img=await image(alt.url+'mixed.png',w,h);
            if (n!==refToken) return;
            reference=img;
        } catch {
            if (n!==refToken) return;
            left.value='target';notify('对照图已失效，已切回本次目标图');
        }
        status();schedule();
    };
    async function open(result,options) {
        if (data===result && target && field) {active=true;controls();schedule();return}
        close();
        const serial=++token;
        data=result;active=true;
        [w,h]=result.report.original;
        const codes=allowedCodes(result.report,palette,materials);
        const colors=codes?.map(rgb);
        hull=colors && gamut(colors);
        minLight=colors && Math.min(...colors.map(lightness));
        onlyOutside.checked=false;
        $('gamutTotal').textContent=$('gamutTotal').title='';
        $('recipe').hidden=$('gamutNote').hidden=true;
        const alive=()=>active&&serial===token;
        selectReference(options);
        $('proofMode').textContent=result.report.mode+shadowTag(result.report);
        const shadow=result.report.shadow_detail,notice=$('shadowAudit');
        notice.hidden=!usesShadow(result.report);
        if (!notice.hidden) {
            const n=shadow?.changed_pixels;
            const text=Number.isSafeInteger(n) && n>=0 && n<=w*h?
                n?'求解时调整了 '+fmt(n)+' 个像素':'没有像素需要调整':'已启用';
            notice.textContent='暗部保色：'+text+'。色差仍按原目标计算。';
        }
        status('载入目标与色差…');
        for(const id of ['errorMean','errorP95','errorPct','worstValue','sampleDelta','proofExtra']) $(id).textContent='—';
        for(const el of pair) {
            el.querySelector('strong').textContent='—';
            el.querySelector('b').style.background='transparent';
        }
        scaleCanvas(canvas,1);scaleCanvas(marks,1);drawHistogram();
        area.setAttribute('aria-busy','true');
        controls();
        try {
            const imgs=await Promise.all(['original','mixed'].map(name=>image(result.url+name+'.png',w,h)));
            if (!alive()) return;
            [target,mixed]=imgs;
            scales.load(result,options,target);
            fitImage();
            const next=await errorField(result,target,alive);
            if (!alive()) return;
            field=next;
            mask=maskRenderer(field.out,w,h);
            controls();updateStats();schedule();status();
        } catch (e) {
            if (!alive()) return;
            if (target) {setLayout('pair');status();notify('色差文件不可用，仍可双图对照和逐点检查')}
            else status('无法载入校色图，返回生成页重试');
        } finally {
            if (alive()) area.setAttribute('aria-busy','false');
        }
    }
    function close() {
        ++token;++refToken;++scan;active=false;
        scales.close();
        external=hull=null;
        clearTimeout(inspectTimer);
        cancelAnimationFrame(inspectFrame);inspectFrame=0;
        data=target=mixed=reference=alternates=field=mask=point=drag=hover=null;
        panes=[];raw=pinned=false;
        canvas.width=marks.width=0;
    }
    function visible(on,result,options=[]) {
        area.hidden=$('proofNav').hidden=!on;
        if (on) open(result,options);
        else close();
    }
    function pick(e) {
        const rect=canvas.getBoundingClientRect(),x=e.clientX-rect.left,y=e.clientY-rect.top;
        for(const p of panes) {
            const b=p.clip;
            if (x>=b.x && y>=b.y && x<b.x+b.w && y<b.y+b.h) {
                const i=Math.floor((x-p.x)/zoom),j=Math.floor((y-p.y)/zoom);
                return {x:i,y:j,dx:x-b.x-b.w/2,dy:y-b.y-b.h/2,inside:i>=0&&j>=0&&i<w&&j<h};
            }
        }
    }
    for(const b of $('proofViews').children) b.onclick=()=>setLayout(b.dataset.proof);
    $('proofSwap').onclick=()=>{orientation=panes.length>1 && panes[1].clip.x!==panes[0].clip.x;schedule()};
    $('proofOriginal').onclick=()=>toggleRaw();
    $('proofFit').onclick=canvas.ondblclick=fitImage;
    $('proofZoom').onclick=actual;
    $('proofLess').onclick=()=>zoomAt(zoom*.8);
    $('proofMore').onclick=()=>zoomAt(zoom*1.25);
    $('toggleHeat').onclick=()=>setLayout(layout==='heat'?'pair':'heat');
    onlyOutside.onchange=filterOutside;
    threshold.oninput=adjustThreshold;
    alpha.oninput=()=>{controls();schedule()};
    bars.onclick=e=>{
        if (!field) return;
        threshold.value=clamp(Math.floor(e.offsetX/bars.clientWidth*256)/20,0,12.7);
        adjustThreshold();
    };
    $('worst').onclick=()=>{
        if (!field) return;
        if (onlyOutside.checked) onlyOutside.click();
        const [x,y]=field.stats.worst;
        cx=x+.5;cy=y+.5;
        zoomAt(Math.max(zoom,7));probe(x,y,true);
    };
    $('toMap').onclick=()=>point&&locate(point.x,point.y,false,selectedBlock);
    $('to3d').onclick=()=>point&&locate(point.x,point.y,true,selectedBlock);
    canvas.onwheel=e=>{
        e.preventDefault();
        const p=pick(e);if(!p)return;
        const dy=e.deltaY*(e.deltaMode===1?16:e.deltaMode===2?canvas.clientHeight:1);
        zoomAt(zoom*Math.exp(clamp(-dy*.0017,-.45,.45)),p.dx,p.dy);
    };
    canvas.onpointerdown=e=>{
        if (!isReady() || e.button!==0 || !pick(e)) return;
        drag={x:e.clientX,y:e.clientY,cx,cy,id:e.pointerId};
        canvas.setPointerCapture(e.pointerId);
    };
    canvas.onpointermove=e=>{
        if (!drag) {
            if (!pinned && isReady()) {
                hover=e;
                if (!inspectFrame) inspectFrame=requestAnimationFrame(()=>{
                    inspectFrame=0;
                    const p=pick(hover);if(p?.inside&&!drag&&!pinned)probe(p.x,p.y);
                });
            }
            return;
        }
        if (drag.id!==e.pointerId) return;
        const x=e.clientX-drag.x,y=e.clientY-drag.y;
        if (!drag.moved && x*x+y*y<9) return;
        drag.moved=true;fitMode=false;cx=drag.cx-x/zoom;cy=drag.cy-y/zoom;schedule();
    };
    canvas.onpointerup=e=>{
        if (drag?.id!==e.pointerId || drag.moved) return;
        const p=pick(e);if (!p?.inside) return;
        probe(p.x,p.y,!(pinned&&p.x===point.x&&p.y===point.y));
    };
    canvas.onlostpointercapture=()=>{drag=null};
    new ResizeObserver(schedule).observe(area);
    return {visible,fitImage,actual,toggleRaw};
}
