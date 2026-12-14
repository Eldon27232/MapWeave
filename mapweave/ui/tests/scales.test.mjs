// SPDX-License-Identifier: GPL-3.0-only
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {Columns,SIDE} from '../columns.js';
import {sampleError} from '../color.js';
import {competingEffects,equalTargets,lensArea,lensPalette,lensPatch,spotDelta,viewValue} from '../lens.js';

const colors=lensPalette({4:'#000000',5:'#ffffff',6:'#ff3300'});
const rgb=v=>[v,v,v,255];
const close=(x,y)=>assert.ok(Math.abs(x-y)<1e-7,x+' ≠ '+y);

test('native RMS(C) is not the same statistic as a/b vector RMS, and percent is already scaled',()=>{
    const r={color_error:{rms_chroma:4,rms_ab:6,chip_span_gt20_pct:31.5,rms_lightness:0,
        views:[{block:16,rms_ab:2.75,mean:.1},{block:2,rms_ab:5}]}};
    assert.equal(viewValue(r,1,'ab'),6);
    assert.equal(viewValue(r,16,'ab'),2.75);
    assert.equal(viewValue(r,2,'ab'),5);
    assert.equal(viewValue(r,1,'light'),0);
    assert.equal(viewValue(r,'rough'),31.5);
    assert.equal(viewValue(r,4,'ab'),null);
    assert.equal(viewValue({color_error:{rms_chroma:4}},1,'ab'),null);
    assert.equal(viewValue({mean_oklab_distance_x100:.35},1),.35);
    assert.equal(viewValue({color_error:{chip_span_gt20_pct:112}},'rough'),null);
});

test('flag better point matching that hides coarse contrast or worse reduced detail, in either direction',()=>{
    const report=(mean,span,pct,far)=>({color_error:{mean,chip_span_mean:span,
        chip_span_gt20_pct:pct,views:[{block:8,mean:far}]}});
    const a=report(.8,12,3,.12),b=report(.5,24,11,.27);
    assert.deepEqual(competingEffects(a,b),{better:'B',rough:true,reversal:8,chromatic:undefined});
    assert.deepEqual(competingEffects(b,a),{better:'A',rough:true,reversal:8,chromatic:undefined});
    assert.equal(competingEffects(a,report(.5,10,2,.08)),null);
    assert.equal(competingEffects(a,report(.8000001,25,5,.27)),null);
    assert.equal(competingEffects(a,{mean_oklab_distance_x100:.1}),null);
});

test('a drop in mean error can still conceal a larger chromatic error after reduction',()=>{
    const a={color_error:{mean:.8,views:[{block:4,mean:.5,rms_ab:.3},{block:16,mean:.3,rms_ab:.19}]}};
    const b={color_error:{mean:.4,views:[{block:16,mean:.2,rms_ab:.21},{block:4,mean:.3,rms_ab:.32}]}};
    assert.deepEqual(competingEffects(a,b),{better:'B',rough:false,reversal:undefined,chromatic:16});
    assert.equal(competingEffects(b,a).better,'A');
});

test('different PNG identities may compare; a single changed pixel in the last strip may not',async()=>{
    const raster=(w,h)=>({naturalWidth:w,naturalHeight:h,pixels:new Uint8ClampedArray(w*h*4)});
    const read=(img,x,y,w,h)=>{
        const bytes=new Uint8ClampedArray(w*h*4);
        for(let j=0;j<h;j++) {
            const i=((y+j)*img.naturalWidth+x)*4;
            bytes.set(img.pixels.subarray(i,i+w*4),j*w*4);
        }
        return bytes;
    };
    const a=raster(1025,65),b=raster(1025,65);
    const same=(next,alive=()=>true)=>equalTargets(a,next,read,alive,async()=>{});
    assert.equal(await same(b),true);
    b.pixels[b.pixels.length-2]=1;
    assert.equal(await same(b),false);
    assert.equal(await same(raster(1024,65)),false);
    assert.equal(await same(b,()=>false),null);
});

test('near samples retain each actual map cell and show the contrast span of the selected group',()=>{
    const area=lensArea(2,1,1,0,0);
    const map=lensPatch(area,[4,4,5,4,4,4,5,5],2,colors);
    assert.deepEqual([map.width,map.height,map.size],[4,2,2]);
    assert.deepEqual([...map.pixels.slice(8,12)],rgb(255));
    assert.deepEqual([...map.pixels.slice(12,16)],rgb(0));
    close(map.span,sampleError([0,0,0],[[255,255,255]]).light);
    assert.equal(lensPatch(area,[4,5],1,colors).span,0);
    assert.throws(()=>lensPatch(area,[4,0],1,colors));
});

test('unrounded 1:4 and 1:9 linear means, not rounded preview swatches',()=>{
    const area=lensArea(1,1,0,0,1);
    const out=lensPatch(area,[4,5,4,5],2,colors);
    const src=lensPatch(area,rgb(188));
    assert.deepEqual([...src.pixels],[...out.pixels]);
    assert.ok(spotDelta(src,out)>0);
    const nine=lensPatch(area,[4,4,5,4,4,5,4,4,5],3,colors);
    close(spotDelta(src,nine),sampleError([188,188,188],[[0,0,0],[0,0,0],[255,255,255]]).delta);
});

test('16×16 windows stay grid-aligned, with no black padding at a partial 257×171 corner',()=>{
    const area=lensArea(257,171,256,170,16);
    assert.deepEqual(area,{x:32,y:0,w:225,h:171,col:14,row:10,block:16});
    const codes=new Uint8Array(area.w*area.h*9).fill(4);
    for(let y=160*3;y<171*3;y++) codes.fill(5,y*area.w*3+224*3,(y+1)*area.w*3);
    const map=lensPatch(area,codes,3,colors);
    assert.deepEqual([map.width,map.height],[15,11]);
    assert.deepEqual([...map.pixels.slice(-4)],rgb(255));
    assert.deepEqual([...map.pixels.slice(-8,-4)],rgb(0));
    const white=lensPatch(lensArea(1,1,0,0,1),rgb(255));
    close(spotDelta(white,map),0);
});

test('a 3×3 input reduced into 2×2 regions still uses all nine source pixels',()=>{
    const area=lensArea(3,3,2,2,2);
    const rgba=[0,0,0,255,255,255,0,255,255].flatMap(rgb);
    const target=lensPatch(area,rgba);
    assert.deepEqual([...target.pixels],[...rgb(188),...rgb(188),...rgb(188),...rgb(255)]);
});

test('native code rectangles cross four pages, include the north offset, and respect cancellation',async()=>{
    const columns=new Columns({url:'',report:{generator_version:'0.8.0',schematic_xyz:[257,128,257]}});
    columns.step=4;
    columns.load=async()=>columns;
    const pages=[];
    columns.chunk=async id=>{
        pages.push(id);
        const bytes=new Uint8Array(SIDE*SIDE*4);
        for(let i=2;i<bytes.length;i+=4)bytes[i]=id+4;
        return bytes;
    };
    assert.deepEqual([...await columns.codes(127,127,2,2)],[4,5,7,8]);
    assert.deepEqual(pages,[0,1,3,4]);
    assert.equal(await columns.codes(257,0,1,1),null);
    assert.equal(await columns.codes(0,1,1,1,()=>false),null);
    assert.deepEqual(pages,[0,1,3,4]);
    columns.legacy=true;
    assert.equal(await columns.codes(0,1,1,1),null);
    columns.step=1;columns.overview=new Uint8Array(257*257*4);
    columns.overview[(257+43)*4+2]=92;
    assert.deepEqual([...await columns.codes(43,1,1,1)],[92]);
});

test('one selected area separates signed lift from the length of the chromatic offset',()=>{
    const target={spot:[.18,.1,-.07]},result={spot:[.21,.06,-.04]};
    close(spotDelta(target,result,'light'),3);
    close(spotDelta(result,target,'light'),-3);
    close(spotDelta(target,result,'ab'),5);
    close(spotDelta(result,target,'ab'),5);
    close(spotDelta(target,result),Math.sqrt(34));
});
