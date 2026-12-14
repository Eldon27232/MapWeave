// SPDX-License-Identifier: GPL-3.0-only
// Continuous mixtures of MapColor entries form a convex hull in *linear*
// RGB. It is an optimistic bound: ignores the group size, quantization,
// column order and height transitions. It is not a test of sRGB8 equality.
import {linear} from './color.js';

const EPS=1e-10, INSIDE=2e-7;
const dot=(a,b)=>a[0]*b[0]+a[1]*b[1]+a[2]*b[2];
const length2=a=>dot(a,a);
const sub=(a,b)=>[a[0]-b[0],a[1]-b[1],a[2]-b[2]];
const cross=(a,b)=>[a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]];
const unit=a=>{const length=Math.sqrt(length2(a));return a.map(x=>x/length)};
const flip=a=>a.map(x=>-x);
const furthest=(points,score)=>points.reduce((a,b)=>score(a)>score(b)?a:b);
const signed=(plane,p)=>dot(plane,p)-plane[3];
const planeAt=(p,n)=>[...n,dot(n,p)];

function supportingPlanes(points) {
    const planes=[];
    function append(v) {
        if (!planes.some(p=>dot(p,v)>1-1e-10 && Math.abs(p[3]-v[3])<1e-8)) planes.push(v);
    }
    const a=points[0], b=furthest(points,p=>length2(sub(p,a)));
    // A point, a segment and a coplanar polygon have no volume. Bound the
    // proper affine subspace on both sides before testing its perimeter.
    function bound(normal) {
        for (const n of [normal,flip(normal)]) append(planeAt(furthest(points,p=>dot(n,p)),n));
    }
    const basis=[[1,0,0],[0,1,0],[0,0,1]];
    if (length2(sub(b,a))<EPS*EPS) {basis.forEach(bound);return planes}
    const axis=unit(sub(b,a));
    const offAxis=p=>cross(axis,sub(p,a));
    const c=furthest(points,p=>length2(offAxis(p)));
    if (length2(offAxis(c))<EPS*EPS) {
        const u=unit(furthest(basis.map(v=>cross(axis,v)),length2));
        [axis,u,cross(axis,u)].forEach(bound);
        return planes;
    }
    const normal=unit(offAxis(c));
    const depth=p=>dot(normal,sub(p,a));
    const d=furthest(points,p=>Math.abs(depth(p)));
    if (Math.abs(depth(d))<EPS) {
        bound(normal);
        const ortho=cross(normal,axis);
        const sorted=points.slice().sort((u,v)=>dot(axis,sub(u,v))||dot(ortho,sub(u,v)));
        const half=order=>{
            const chain=[];
            for(const p of order) {
                while(chain.length>=2 && dot(normal,cross(sub(chain.at(-1),chain.at(-2)),sub(p,chain.at(-1))))<=EPS) chain.pop();
                chain.push(p);
            }
            for(let i=1;i<chain.length;i++) append(planeAt(chain[i],unit(cross(sub(chain[i],chain[i-1]),normal))));
        };
        half(sorted);half(sorted.reverse());
        return planes;
    }

    // Incremental convex hull. Retain the original tetrahedron centroid as
    // a fixed interior orientation witness when stitching a visible rim.
    const center=a.map((x,i)=>(x+b[i]+c[i]+d[i])/4);
    let faces=[];
    const tip=(i,j,k)=>{
        let n=cross(sub(points[j],points[i]),sub(points[k],points[i]));
        if (length2(n)<1e-24) return;
        if (dot(n,sub(center,points[i]))>0) n=flip(n);
        faces.push({plane:planeAt(points[i],unit(n)),edges:[[i,j],[j,k],[k,i]]});
    };
    const [u,v,w]=[b,c,d].map(p=>points.indexOf(p));
    tip(0,u,v);tip(0,v,w);tip(0,w,u);tip(u,v,w);
    for(const [i,p] of points.entries()) {
        const border=new Map();
        faces=faces.filter(f=>{
            if (signed(f.plane,p)<=EPS) return true;
            for(const [a,b] of f.edges) {
                const id=Math.min(a,b)*points.length+Math.max(a,b);
                if (!border.delete(id)) border.set(id,[a,b]);
            }
            return false;
        });
        for (const [a,b] of border.values()) tip(a,b,i);
    }
    for(const f of faces) append(f.plane);
    return planes;
}

export function gamut(rgb) {
    const points=Array.from(new Map(rgb.map(c=>[c.join(','),linear(c)])).values());
    if (!points.length) throw Error('空色盘');
    const planes=supportingPlanes(points);
    // Layout by channel value, then plane. Inside the scan loop, all
    // operations are additions and comparisons within three cache lines.
    const size=planes.length,channel=Array.from({length:3},()=>new Float64Array(size*256));
    for(let v=0;v<256;v++) {
        const t=linear([v,v,v])[0];
        for(let i=0;i<size;i++) {
            const k=v*size+i;
            channel[0][k]=t*planes[i][0];channel[1][k]=t*planes[i][1];
            channel[2][k]=planes[i][3]+INSIDE-t*planes[i][2];
        }
    }
    const [red,green,blue]=channel;
    function outside(r,g,b) {
        r*=size;g*=size;b*=size;
        for(let i=0;i<size;i++) if(red[r+i]+green[g+i]>blue[b+i]) return true;
        return false;
    }
    return {outside,size};
}

export function allowedCodes(report,palette,materials) {
    const {palette_codes:codes}=report.color_error||{};
    if (Array.isArray(codes)) return codes.length && codes.every(c=>palette[c]) ? codes : null;
    // Compatibility for bundled examples generated before the audit
    // recorded the concrete palette. Do not guess on a schema mismatch.
    const {allow=[],exclude=[],height}=report.settings||{};
    const bases=new Set(materials.filter(m=>!exclude.includes(m.id)&&(!allow.length||allow.includes(m.id))).map(m=>m.base));
    const valid=Object.keys(palette).map(Number).filter(c=>bases.has(c>>2) &&
        (c>>2===12 ? [10,5,1][c&3]<=height : height>1 || (c&3)===1));
    return valid.length && valid.length===report.available_colors ? valid : null;
}

// One extra bit per target pixel, no copy of the underlying image.
// Keep the aggregate bins as well so a threshold change never rescans it.
export function scanTile(hull,rgba,field,stride,x,y,width,height,mask,bins) {
    let m=0,total=0;
    for(let row=0;row<height;row++) {
        let i=(y+row)*stride+x;
        for(let col=0;col<width;col++,i++,m+=4) {
            if (!hull.outside(rgba[m],rgba[m+1],rgba[m+2])) continue;
            mask[i>>3]|=1<<(i&7);
            bins[field[i]]++;total++;
        }
    }
    return total;
}
