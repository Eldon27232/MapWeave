// SPDX-License-Identifier: GPL-3.0-only
// The proof lens compares decoded solver targets, not file names, encoded
// PNG bytes, nominal source sizes or rounded mixed.png preview pixels.
import {encode,linear,lab} from './color.js';
import {clamp} from './model.js';

export const blocks=[1,2,4,8,16];
const valid=v=>Number.isFinite(v)&&v>=0?v:null;
export function viewValue(report,block,metric='mean') {
    const stats=report?.color_error;
    if (block===0) return valid(stats?.chip_span_mean);
    if (block==='rough') {
        const v=valid(stats?.chip_span_gt20_pct);
        return v<=100?v:null;
    }
    if (!blocks.includes(block) || !['ab','light','mean'].includes(metric)) return null;
    if (block===1) {
        // At the native scale rms_chroma is RMS(ΔC), NOT the length of
        // the (Δa, Δb) vector. Never compare the two definitions.
        if (metric==='mean') return valid(stats?.mean??report?.mean_oklab_distance_x100);
        return valid(stats?.[metric==='ab'?'rms_ab':'rms_lightness']);
    }
    const row=Array.isArray(stats?.views)?stats.views.find(v=>v?.block===block):null;
    return valid(row?.[metric==='ab'?'rms_ab':metric==='mean'?'mean':'rms_lightness']);
}

// Compare at displayed precision, not on hidden floating-point noise.
// Flag either direction: a lower point error need not mean lower error
// after area reduction, nor lower contrast within one small group.
export const difference=(a,b,n)=>a===null || b===null ? null : Number((b-a).toFixed(n));
export function competingEffects(a,b) {
    const delta=(size,n=3,metric='mean')=>difference(viewValue(a,size,metric),viewValue(b,size,metric),n);
    const point=delta(1);
    if (!point) return null;
    const worse=n=>n!==null && point*n<0;
    const last=metric=>blocks.slice(1).filter(size=>worse(delta(size,3,metric))).at(-1);
    // A lower average distance can still conceal a larger chromatic
    // component. Check the a/b plane independently, even on the ΔE tab.
    const reversal=last('mean'),chromatic=last('ab');
    const rough=worse(delta(0,2)) && worse(delta('rough',1));
    return (rough || reversal || chromatic)?{better:point<0?'B':'A',reversal,chromatic,rough}:null;
}

export async function equalTargets(a,b,read,alive,yieldFrame) {
    const {naturalWidth:w,naturalHeight:h}=a;
    if (!w || !h || w!==b.naturalWidth || h!==b.naturalHeight) return false;
    let until=performance.now()+7;
    for(let y=0;y<h;y+=64) for(let x=0;x<w;x+=1024) {
        if (!alive()) return null;
        const width=Math.min(w-x,1024),height=Math.min(h-y,64);
        // Both canonical targets are opaque sRGB. Each getImageData call
        // returns its own RGBA buffer, bounded by one small strip.
        const rgba=img=>{
            const bytes=read(img,x,y,width,height);
            return new Uint32Array(bytes.buffer,bytes.byteOffset,width*height);
        };
        const u=rgba(a),v=rgba(b);
        for(let i=0;i<u.length;i++) if(u[i]!==v[i]) return false;
        if (performance.now()>until) {await yieldFrame();until=performance.now()+7}
    }
    return alive()?true:null;
}

// Keep the same area in both runs, even if their sample factors differ.
// Shrunk grids stay anchored to (0,0); a partial right or bottom group
// consists only of the real remaining pixels. A loupe is not a full frame.
export function lensArea(w,h,x,y,block) {
    const side=block===0?9:block===1?31:15;
    const step=block||1;
    const axis=(p,n)=>{
        const i=Math.floor(p/step),count=Math.ceil(n/step);
        const start=clamp(i-(side>>1),0,Math.max(0,count-side));
        const offset=start*step;
        return {offset,length:Math.min(n-offset,side*step),i:i-start};
    };
    const a=axis(x,w),b=axis(y,h);
    return {x:a.offset,y:b.offset,w:a.length,h:b.length,col:a.i,row:b.i,block};
}

const channel=Float64Array.from({length:256},(_,i)=>linear([i,i,i])[0]);
export function lensPalette(palette) {
    const table=new Float64Array(256*4);
    table.fill(NaN);
    for(const [code,hex] of Object.entries(palette)) {
        const c=linear(hex.slice(1).match(/../g).map(v=>parseInt(v,16)));
        table.set([...c,lab(...c)[0]],4*code);
    }
    return table;
}

// For target pixels supply RGBA; for maps, raw 8-bit game codes and the
// native factor (1, 2, 3). Size is bounded: at most (15×16×3)² map cells.
export function lensPatch(area,bytes,k=1,palette=null) {
    const {block,w,h,col,row}=area;
    if (!bytes || bytes.length!==w*h*k*k*(palette?1:4)) throw Error('局部数据不完整');
    const step=(block||1)*k,stride=w*k,rows=h*k;
    const width=Math.ceil(stride/step),height=Math.ceil(rows/step);
    const size=block?1:k;
    const pixels=new Uint8ClampedArray(width*height*size*size*4);
    const put=(x,y,r,g,b)=>{
        const i=(y*width*size+x)*4;
        pixels[i]=encode(r);pixels[i+1]=encode(g);pixels[i+2]=encode(b);pixels[i+3]=255;
    };
    let spot,span;
    for (let j=0;j<height;j++) for (let i=0;i<width;i++) {
        const left=i*step,top=j*step;
        const right=Math.min(stride,left+step),bottom=Math.min(rows,top+step);
        let r=0,g=0,b=0,low=Infinity,high=-Infinity;
        const inspect=!block && i===col && j===row && palette;
        for (let z=top;z<bottom;z++) {
            let p=z*stride+left;
            for (let x=left;x<right;x++,p++) {
                let u,v,t;
                if (palette) {
                    const id=bytes[p]*4;
                    u=palette[id];v=palette[id+1];t=palette[id+2];
                    if (inspect) {low=Math.min(low,palette[id+3]);high=Math.max(high,palette[id+3])}
                } else {
                    u=channel[bytes[p*4]];v=channel[bytes[p*4+1]];t=channel[bytes[p*4+2]];
                }
                r+=u;g+=v;b+=t;
                if (!block) put(x,z,u,v,t);
            }
        }
        const count=(right-left)*(bottom-top);
        if (!Number.isFinite(r+g+b)) throw Error('色码不在当前色盘');
        r/=count;g/=count;b/=count;
        if (block) put(i,j,r,g,b);
        if (i===col && j===row) {
            spot=lab(r,g,b);
            if (inspect) span=100*(high-low);
        }
    }
    return {pixels,width:width*size,height:height*size,size,spot,span};
}
// Unlike the global RMS, a local lightness difference retains direction.
export function spotDelta(a,b,metric='mean') {
    const dl=b.spot[0]-a.spot[0],da=b.spot[1]-a.spot[1],db=b.spot[2]-a.spot[2];
    if (metric==='light') return 100*dl;
    if (metric==='ab') return 100*Math.hypot(da,db);
    return 100*Math.hypot(dl,da,db);
}
