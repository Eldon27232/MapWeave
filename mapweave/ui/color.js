// SPDX-License-Identifier: GPL-3.0-only
import {clamp} from './model.js';

const decode = s => s<=.04045 ? s/12.92 : ((s+.055)/1.055)**2.4;
const lin = Float64Array.from({length:256},(_,i)=>decode(i/255));
export const linear = rgb => [lin[rgb[0]],lin[rgb[1]],lin[rgb[2]]];
export const lightness = rgb => lab(...linear(rgb))[0];
export const encode = c => Math.round(255*(c<=.0031308 ? 12.92*c : 1.055*c**(1/2.4)-.055));
const lut = Uint8Array.from({length:65537},(_,i)=>encode(i/65536));
const toByte = c => lut[Math.round(clamp(c,0,1)*65536)];

// Viewport-only preview. The native engine always resamples the original
// file independently in premultiplied linear light, never this canvas.
export function applyTone(data,{exposure,contrast,saturation}) {
    const slope = 2**exposure*contrast, offset = .18*(1-contrast);
    const channel = lin.map(v=>v*slope+offset);
    for (let i=0;i<data.length;i+=4) {
        const r=channel[data[i]],g=channel[data[i+1]],b=channel[data[i+2]];
        const y=(.2126*r+.7152*g+.0722*b)*(1-saturation);
        const alpha=data[i+3]/255;
        data[i] = toByte(clamp(r*saturation+y,0,1)*alpha+1-alpha);
        data[i+1] = toByte(clamp(g*saturation+y,0,1)*alpha+1-alpha);
        data[i+2] = toByte(clamp(b*saturation+y,0,1)*alpha+1-alpha);
        data[i+3]=255;
    }
    return data;
}

export function lab(r,g,b) {
    const l=Math.cbrt(.41222146*r+.53633255*g+.051445995*b);
    const m=Math.cbrt(.2119035*r+.6806995*g+.10739696*b);
    const s=Math.cbrt(.08830246*r+.28171885*g+.6299787*b);
    return [
        .21045426*l+.7936178*m-.004072047*s,
        1.9779985*l-2.4285922*m+.4505937*s,
        .025904037*l+.78277177*m-.80867577*s
    ];
}
export function sampleError(target,colors) {
    let r=0,g=0,b=0;
    for (const rgb of colors) {
        r+=lin[rgb[0]]; g+=lin[rgb[1]]; b+=lin[rgb[2]];
    }
    r/=colors.length;g/=colors.length;b/=colors.length;
    const a=lab(lin[target[0]],lin[target[1]],lin[target[2]]), c=lab(r,g,b);
    const light=(c[0]-a[0])*100;
    const chroma=(Math.hypot(c[1],c[2])-Math.hypot(a[1],a[2]))*100;
    const delta=Math.hypot(light,(c[1]-a[1])*100,(c[2]-a[2])*100);
    return {delta,light,chroma,rgb:[r,g,b].map(encode)};
}
export const quantize = d => Math.min(255,Math.round(d*20));
export const hex = rgb => '#'+Array.from(rgb).slice(0,3).map(n=>n.toString(16).padStart(2,'0')).join('').toUpperCase();

// Aggregates and point reads remain independent of the quantized display
// mask. Values near a bin edge may round to the adjacent 0.05 interval.
export function histogram(bytes) {
    const bins = new Uint32Array(256);
    for(let i=0;i<bytes.length;i++) bins[bytes[i]]++;
    return bins;
}
export function percentile(bins,count,q) {
    let rank=Math.ceil(count*q);
    for(let i=0;i<bins.length;i++) if ((rank-=bins[i])<=0) return i/20;
    return 0;
}
export function heatLut(threshold) {
    const colors=[[38,138,210],[36,202,194],[248,209,82],[251,111,54],[244,52,105]];
    const palette = new Uint8Array(256*4);
    const end=Math.min(255,Math.max(80,threshold*3));
    for (let i=threshold;i<256;i++) {
        const t=clamp((i-threshold)/Math.max(1,end-threshold),0,1)*(colors.length-1);
        const j=Math.min(colors.length-2,Math.floor(t)), k=t-j;
        for(let ch=0;ch<3;ch++) palette[4*i+ch]=Math.round(colors[j][ch]*(1-k)+colors[j+1][ch]*k);
        palette[4*i+3]=255;
    }
    return {palette,end};
}
