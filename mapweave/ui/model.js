// SPDX-License-Identifier: GPL-3.0-only
// Coordinates are on the EXIF-oriented source, measured from its outer edge.
// A frame is a recipe, never a replacement for the original file.
export const clamp = (v,lo,hi) => Math.max(lo, Math.min(hi,v));
export const factor = mode => mode === '1:9' ? 3 : mode === '1:1' ? 1 : 2;
export const validModes = ['1:1','1:4','1:9','both'];
export const validQuality = ['high','fast','ultra'];
export const cpuOnly = (mode,quality) => mode==='1:1' || mode==='1:9' || quality==='ultra';
export const neutral = Object.freeze({exposure:0,contrast:1,saturation:1});
export const fmt = n => n.toLocaleString('en-US');
export const TILE = 128;
export const MAX_EDGE = 32768;
const MAX_AREA = 100000000;

export function canvasSize(width,height) {
    return [width,height].every(n => Number.isInteger(n) && n > 0 && n <= MAX_EDGE) &&
        width*height <= MAX_AREA;
}
// A 3x3 sample cannot be split. Round *inwards* so a request for one map
// cannot accidentally turn into a two-map job. Surface the tail in the UI.
export function wallSize(cols,rows,mode) {
    const k = factor(mode);
    return [Math.floor(cols*TILE/k), Math.floor(rows*TILE/k)];
}
export function wallInfo(width,height,mode) {
    const k = factor(mode);
    const x = width*k, z = height*k;
    const cols = Math.ceil(x/TILE), rows = Math.ceil(z/TILE);
    return {x,z,cols,rows,count:cols*rows,dx:cols*TILE-x,dz:rows*TILE-z};
}
export function originalFrame(source) {
    return {width:source.w,height:source.h,x:0,y:0,w:source.w,h:source.h,filter:'lanczos3'};
}
export function isOriginal(f,source) {
    return f.x === 0 && f.y === 0 && f.width === source.w && f.height === source.h &&
        f.w === source.w && f.h === source.h;
}
export function fitFrame(source,width,height,fit='cover',filter='lanczos3') {
    const units = (fit==='cover' ? Math.min : Math.max)(source.w/width,source.h/height);
    const w = units*width, h = units*height;
    return {width,height,x:(source.w-w)/2,y:(source.h-h)/2,w,h,filter};
}
export function moveFrame(f,source,x,y) {
    // Drag inside the source on cropped axes and through the padding on
    // letterboxed axes. A fully cropped-out picture is never intentional.
    const limit = (v,delta) => clamp(v,Math.min(0,delta),Math.max(0,delta));
    return {...f,x:limit(x,source.w-f.w),y:limit(y,source.h-f.h)};
}
export function zoomFrame(f,source,requested,u=.5,v=.5) {
    const full = fitFrame(source,f.width,f.height,'contain').w;
    const w = clamp(requested, Math.max(1, f.width/f.height), full);
    const h = w*f.height/f.width;
    return moveFrame({...f,w,h},source,f.x+(f.w-w)*u,f.y+(f.h-h)*v);
}
export function readFrame(frame,source) {
    if (frame == null) return originalFrame(source);
    const {width,height,x,y,w,h,filter} = frame;
    if (!canvasSize(width,height) || ![x,y,w,h].every(v=>Number.isFinite(v)&&Math.abs(v)<=1e8) ||
        w<1e-6 || h<1e-6 ||
        x>=source.w || y>=source.h || x+w<=0 || y+h<=0 ||
        !['lanczos3','nearest'].includes(filter)) throw Error('工程的构图范围或尺寸无效');
    return {width,height,x,y,w,h,filter};
}
export function readTone(tone) {
    const {exposure,contrast,saturation} = tone ?? neutral;
    if (![exposure,contrast,saturation].every(Number.isFinite) ||
        exposure < -2 || exposure > 2 || contrast < .5 || contrast > 1.5 ||
        saturation < 0 || saturation > 2) throw Error('工程的调色参数无效');
    return {exposure,contrast,saturation};
}
export function recipe(source,frame,tone) {
    const out = {};
    if (!isOriginal(frame,source)) out.frame = {...frame};
    if (Object.keys(neutral).some(k=>tone[k]!==neutral[k])) out.tone = {...tone};
    return out;
}

// A rendering intent, not a source edit. Omitting false keeps default
// recipes (including the bundled example and old projects) byte-compatible.
export function shadowConfig(value) {
    if (value===undefined || value===false) return {};
    if (value===true) return {shadow_detail:true};
    throw Error('暗部保色选项无效');
}
export function usesShadow(report) {
    return (report?.shadow_detail?.enabled??report?.settings?.shadow_detail)===true;
}
export const shadowTag = report => usesShadow(report)?' · 暗部':'';

// Use settings that can affect the placed blocks, not transient IDs or
// machine options. A re-opened project can recover the correct checklist,
// while two identically sized crops cannot silently inherit one another.
export function planKey(report,config) {
    const {mode,generator_version,original,map_pixels} = report;
    const {frame,tone,height,accuracy,exclude=[],costs={},cost_weight,distances} = config;
    return JSON.stringify([generator_version,mode,original,map_pixels,
        mode==='1:1'?null:config.quality,height,accuracy,
        [...exclude].sort(),Object.entries(costs).sort(([a],[b])=>a<b?-1:a>b?1:0),
        cost_weight,distances,frame&&[frame.width,frame.height,frame.x,frame.y,frame.w,frame.h,frame.filter],
        tone&&[tone.exposure,tone.contrast,tone.saturation],
        ...(config.shadow_detail===true?['shadow_detail']:[])]);
}

export function nextUnbuilt(count,done,from) {
    for(let step=1;step<=count;step++) {
        const i = (from + step) % count;
        if (!done.has(i)) return i;
    }
    return -1;
}
export function packMarks(done) {
    const runs = [];
    for (const id of [...done].sort((a,b)=>a-b)) {
        const last = runs.at(-1);
        if (last && id===last[0]+last[1]) last[1]++;
        else runs.push([id,1]);
    }
    return runs;
}
export function unpackMarks(runs,count) {
    if (!Array.isArray(runs) || !Number.isSafeInteger(count) || count<0 || count>1000000) return new Set();
    const done = new Set();
    let stop = 0;
    for (const run of runs) {
        if (!Array.isArray(run) || run.length!==2) return new Set();
        const [start,n] = run;
        if (!Number.isInteger(start) || !Number.isInteger(n) || start<stop || n<1 || start+n>count)
            return new Set();
        stop = start+n;
        for (let id=start;id<stop;id++) done.add(id);
    }
    return done;
}
