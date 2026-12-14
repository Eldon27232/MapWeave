// SPDX-License-Identifier: GPL-3.0-only
// From mapweave/: node --test ui/tests
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {applyTone,heatLut,histogram,percentile,quantize,sampleError} from '../color.js';
import {canvasSize,cpuOnly,fitFrame,moveFrame,neutral,nextUnbuilt,originalFrame,
        packMarks,planKey,readFrame,readTone,recipe,shadowConfig,shadowTag,usesShadow,unpackMarks,wallInfo,wallSize,zoomFrame} from '../model.js';
import {allowedCodes,gamut,scanTile} from '../gamut.js';
import {packStock,stockPlan,stockTable,unpackStock} from '../stock.js';

const source={w:384,h:256};
const black=[0,0,0], white=[255,255,255];
const {palette,materials}=JSON.parse(readFileSync(new URL('../catalog.json',import.meta.url)));
const rgb=c=>palette[c].slice(1).match(/../g).map(part=>parseInt(part,16));

test('preserve untouched input, bound allocations, enforce host frame + tone limits',()=>{
    const original=originalFrame(source);
    assert.deepEqual(recipe(source,original,neutral),{});
    assert.deepEqual(readFrame(null,source),original);
    assert.equal(canvasSize(10000,10000),true);
    assert.equal(canvasSize(10001,10000),false);
    assert.equal(canvasSize(32769,1),false);
    assert.equal(canvasSize(.5,1),false);
    for (const patch of [{w:1e-7},{w:1e8+1},{x:Infinity},{x:384},{height:-1},{filter:'unknown'}])
        assert.throws(()=>readFrame({...original,...patch},source));
    assert.throws(()=>readTone({...neutral,contrast:NaN}));
    assert.throws(()=>readTone({...neutral,exposure:-2.1}));
    assert.deepEqual(readTone({...neutral,saturation:0}),{...neutral,saturation:0});
});

test('contain, cover, clamps and cursor-anchored fractional zoom',()=>{
    const cover=fitFrame(source,1024,576);
    assert.deepEqual([cover.x,cover.y,cover.w,cover.h],[0,20,384,216]);
    assert.equal(moveFrame(cover,source,30,90).y,40);
    assert.equal(moveFrame(cover,source,30,90).x,0);
    const contain=fitFrame(source,256,256,'contain','nearest');
    assert.deepEqual([contain.x,contain.y,contain.w,contain.h],[0,-64,384,384]);
    assert.equal(moveFrame(contain,source,-10,-260).y,-128);
    const f=zoomFrame(cover,source,193.125,.6,.25);
    assert.ok(Math.abs(f.x+f.w*.6-384*.6)<1e-9);
    assert.ok(Math.abs(f.y+f.h*.25-(20+216*.25))<1e-9);
    assert.equal(f.w/f.h,16/9);
});

test('complete 3×3 groups fit requested sheet counts, including tail and both modes',()=>{
    assert.deepEqual(wallSize(1,1,'1:9'),[42,42]);
    assert.deepEqual(wallSize(6,4,'1:9'),[256,170]);
    assert.deepEqual(wallSize(40,23,'both'),[2560,1472]);
    assert.deepEqual(wallInfo(2560,1440,'1:9'),{x:7680,z:4320,cols:60,rows:34,count:2040,dx:0,dz:32});
    for (const mode of ['1:1','1:4','1:9','both']) for (let i=1;i<=256;i++) {
        const info=wallInfo(...wallSize(i,257-i,mode),mode);
        assert.equal(info.cols,i);
        assert.equal(info.rows,257-i);
        assert.ok(info.dx>=0&&info.dx<=2&&info.dz>=0&&info.dz<=2);
    }
    assert.equal(cpuOnly('1:9','high'),true);
    assert.equal(cpuOnly('1:4','ultra'),true);
    assert.equal(cpuOnly('both','high'),false);
});

test('linear-light grading and unquantized group readings',()=>{
    const pixels=Uint8ClampedArray.of(0,0,0,0,255,0,0,255,128,128,128,255);
    applyTone(pixels,{...neutral,saturation:0});
    assert.deepEqual([...pixels],[255,255,255,255,127,127,127,255,128,128,128,255]);
    const result=sampleError([188,188,188],[black,white,white,black]);
    assert.deepEqual(result.rgb,[188,188,188]);
    assert.ok(result.delta>0 && result.delta<.2);
    assert.equal(sampleError(black,Array(9).fill(black)).delta,0);
    assert.ok(Math.abs(sampleError(black,[[17,17,17]]).delta-17.7638)<.001);
});

test('heat steps are 0.05, high values saturate, and visibility is inclusive',()=>{
    const values=[0,.049,1.2,12.7,12.73,18].map(quantize);
    assert.deepEqual(values,[0,1,24,254,255,255]);
    const bins=histogram(values);
    assert.equal(percentile(bins,6,.5),1.2);
    const lut=heatLut(24);
    assert.equal(lut.palette[23*4+3],0);
    assert.equal(lut.palette[24*4+3],255);
    assert.equal(lut.palette[255*4+3],255);
});

test('convex support handles points, segments, planes, duplicate entries and full dimensional palettes',()=>{
    const a=gamut([black,black]);
    assert.ok(!a.outside(...black) && a.outside(0,0,1));
    const b=gamut([black,white,[64,64,64]]);
    assert.ok(!b.outside(85,85,85) && b.outside(85,86,85));
    const c=gamut([black,[255,0,0],[0,255,0],[255,255,0],[128,0,0]]);
    assert.ok(!c.outside(128,128,0) && c.outside(128,128,1));
    const d=gamut([black,[255,0,0],[0,255,0],[0,0,255]]);
    assert.equal(d.size,4);
    // 150+150+150 exceeds 255, but in linear RGB this mixture is in gamut.
    assert.ok(!d.outside(150,150,150) && d.outside(160,160,160));
    const cube=Array.from({length:8},(_,i)=>[i&1?255:0,i&2?255:0,i&4?255:0]);
    assert.equal(gamut(cube).size,6);
    assert.ok(!gamut(cube).outside(68,112,159));
});

test('vanilla MapColor palette agrees with independent supporting plane enumeration',()=>{
    const codes=Object.keys(palette).map(Number);
    const all=gamut(codes.map(rgb));
    assert.equal(codes.length,183);
    assert.equal(all.size,42);
    for (const code of codes) assert.equal(all.outside(...rgb(code)),false);
    assert.equal(all.outside(...black),true);
    assert.equal(all.outside(...white),false);
    const old={settings:{height:32,exclude:['lapis_block','oak_leaves']},available_colors:177};
    assert.equal(allowedCodes(old,palette,materials).length,177);
    assert.equal(allowedCodes({...old,available_colors:183},palette,materials),null);
    assert.deepEqual(allowedCodes({color_error:{palette_codes:[33]}},palette,materials),[33]);
    assert.deepEqual(allowedCodes({settings:{height:1,allow:['oak_leaves']},available_colors:1},palette,materials),[50]);
});

test('streaming gamut filter crosses byte and scanline boundaries without counting hidden pixels',()=>{
    const mask=new Uint8Array(3),bins=new Uint32Array(256);
    const field=Uint8Array.from({length:18},(_,i)=>i);
    const pixels=Uint8Array.from([white,black,black,white].flatMap(p=>[...p,255]));
    const total=scanTile(gamut([white]),pixels,field,9,7,0,2,2,mask,bins);
    assert.equal(total,2);
    assert.deepEqual([...mask],[0,1,1]);
    assert.equal(bins[8],1);assert.equal(bins[16],1);assert.equal(bins[17],0);
});

test('project marks are bounded by plan, sorted, coalesced and validated on reopen',()=>{
    const marks=new Set([1023,0,2,1,6]);
    assert.deepEqual(packMarks(marks),[[0,3],[6,1],[1023,1]]);
    assert.deepEqual(unpackMarks(packMarks(marks),1024),marks);
    for (const runs of [[[0,5],[4,1]],[[-1,1]],[[0,1001]],[[1,1.5]],[[0,0]],null])
        assert.equal(unpackMarks(runs,1000).size,0);
    assert.equal(nextUnbuilt(1024,marks,1023),3);
    assert.equal(nextUnbuilt(3,marks,0),-1);
    const r={generator_version:'0.8.0',mode:'1:4',original:[10,10],map_pixels:[20,20]};
    const c={height:32,accuracy:.7,exclude:['a','b'],costs:{a:2,b:1},quality:'high'};
    const key=planKey(r,c);
    assert.equal(planKey(r,{...c,exclude:['b','a'],costs:{b:1,a:2},threads:2}),key);
    assert.notEqual(planKey(r,{...c,tone:{...neutral,exposure:.1}}),key);
    assert.notEqual(planKey(r,{...c,quality:'ultra'}),key);
});

test('packed stock can be edited in chests, shulkers, stacks or items without hiding shortages',()=>{
    assert.equal(packStock([3,46,2,14]),359566);
    assert.deepEqual(unpackStock(359566),[3,46,2,14]);
    for (const n of [0,1,63,64,1727,1728,93312,1e10]) assert.equal(packStock(unpackStock(n)),n);
    for (const a of [[-1,0,0,0],[0,0,0,1e10+1],[0,.1,0,0]]) assert.equal(packStock(a),null);
    const data=[{m:materials[0],n:100},{m:materials[1],n:200}];
    const plan=stockPlan(data,5,{[materials[0].id]:150,[materials[1].id]:40});
    assert.equal(plan.missing,170);assert.equal(plan.boxes,1);
    assert.equal(plan.rows[0].excess,45);
    assert.equal(stockTable(plan.rows,5).split('\r\n')[1].split('\t')[7],'45');
});

test('shadow intent is strictly optional, distinct from source tone, and backward-compatible for saved plans',()=>{
    assert.deepEqual(shadowConfig(),{});
    assert.deepEqual(shadowConfig(false),{});
    assert.deepEqual(shadowConfig(true),{shadow_detail:true});
    for(const bad of [1,0,null,'true','false',{}]) assert.throws(()=>shadowConfig(bad));
    assert.equal(shadowTag({}),'');
    assert.ok(usesShadow({settings:shadowConfig(true)}));
    assert.ok(shadowTag({shadow_detail:{enabled:true,changed_pixels:0}}).includes('暗部'));
    assert.equal(usesShadow({settings:shadowConfig(true),shadow_detail:{enabled:false}}),false);
    for (const [mode,k] of [['1:1',1],['1:4',2],['1:9',3]]) {
        const report={generator_version:'0.8.0',mode,original:[8,4],map_pixels:[8*k,4*k]};
        const cfg={height:32,quality:'high',accuracy:.8};
        const legacy=JSON.stringify(['0.8.0',mode,[8,4],[8*k,4*k],k===1?null:'high',32,.8,[],[],null,null,null,null]);
        assert.equal(planKey(report,cfg),legacy);
        assert.equal(planKey(report,{...cfg,shadow_detail:false}),legacy);
        assert.notEqual(planKey(report,{...cfg,shadow_detail:true}),legacy);
    }
});
