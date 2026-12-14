// SPDX-License-Identifier: GPL-3.0-only
// From the project directory: node --test ui/tests/logic.test.mjs
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {Columns, SIDE} from '../columns.js';
import {materialMatcher, stockPlan, stockTable} from '../stock.js';

const blue = {id:'blue_terracotta', name:'蓝色陶瓦'};
const light = {id:'light_blue_terracotta', name:'淡蓝色陶瓦'};
const counts = list => list.map((n,i) => ({m:i ? light : blue,n}));

test('reserve uses integer arithmetic, rounds up per material, then packs into boxes', () => {
    assert.equal(stockPlan(counts([100]),10).target,110);
    assert.equal(stockPlan(counts([1728]),.1).target,1730);
    assert.equal(stockPlan(counts([1729,1]),0).boxes,3);
    const plan = stockPlan(counts([330163,45767,38780,25524,12904,5226]),0);
    assert.equal(plan.total,458364);
    assert.equal(plan.boxes,269);
    assert.equal(plan.rows.at(-1).boxes,4);
});

test('one large chest is exactly 54 shulkers, with surplus kept separate in TSV', () => {
    const {rows} = stockPlan(counts([54*1728,54*1728+1]),0);
    assert.deepEqual(rows.map(r => [r.chests,r.loose]),[[1,0],[1,1]]);
    const lines = stockTable(rows,0).split('\r\n');
    assert.equal(lines.length,3);
    assert.equal(lines[1].split('\t')[0],'minecraft:blue_terracotta');
    assert.equal(lines[2].split('\t').at(-1),'1727');
});

test('a full name or ID cannot also edit light blue; generic queries remain useful', () => {
    const all = [light,blue];
    for (const q of ['minecraft:blue_terracotta',' Blue_Terracotta ','蓝色陶瓦']) {
        assert.deepEqual(all.filter(materialMatcher(all,q)),[blue]);
    }
    assert.deepEqual(all.filter(materialMatcher(all,'陶瓦')),all);
    assert.deepEqual(all.filter(materialMatcher(all,'unknown')),[]);
});

function structure(step=4,version='0.7.0') {
    const source = new Columns({url:'',report:{generator_version:version,schematic_xyz:[259,384,257]}});
    const w = Math.ceil(259/step), l = Math.ceil(257/step);
    const base = new ArrayBuffer(12 + 4*w*l);
    const header = new DataView(base);
    [w,l,step].forEach((n,i)=>header.setUint32(4*i,n,true));
    const reads = [];
    source.bytes = async file => {
        reads.push(file);
        if (file === 'structure.bin') return base;
        const page = new Uint8Array(SIDE*SIDE*4);
        // Distinct coordinates in every page, including the partial edges.
        page.set([17,1,48,10],0);
        page.set([42,0,116,1],(SIDE-1)*4);
        page.set([91,0,117,1],2*4);
        return page.buffer;
    };
    return {source,base,reads};
}

test('projection Z includes the north row; exact pages cross X/Z 128 independently', async () => {
    const {source, reads} = structure();
    const [first, second] = await Promise.all([source.at(128,128),source.at(255,128)]);
    assert.deepEqual(first,{y:273,code:48,depth:10});
    assert.deepEqual(second,{y:42,code:116,depth:1});
    assert.deepEqual(reads,['structure.bin','detail.bin?chunk=4']);
    assert.ok(source.cached(128,128));
    assert.equal((await source.at(258,256)).y,91);
    assert.equal(reads.at(-1),'detail.bin?chunk=8');
    assert.equal(await source.at(259,256),null);
    assert.equal(await source.at(0,257),null);
    assert.equal(await source.at(-1,0),null);
    assert.equal(await source.at(.5,0),null);
    assert.equal(reads.length,3);
});

test('step 1 uses intact rows; a subsampled old file must not invent exact heights', async () => {
    const {source,base,reads} = structure(1,'0.6.3');
    new Uint8Array(base).set([15,0,50,1],12+4*259);
    assert.deepEqual(await source.at(0,1),{y:15,code:50,depth:1});
    assert.deepEqual(reads,['structure.bin']);
    const old = structure(4,'0.6.3');
    assert.equal(await old.source.at(0,1),null);
    assert.deepEqual(old.reads,['structure.bin']);
});

test('reject an inconsistent overview and truncated details, then permit a retry', async () => {
    const {source,base} = structure();
    const bytes = source.bytes;
    source.bytes = async () => base.slice(0,-4);
    await assert.rejects(source.load(),/尺寸/);
    source.bytes = async file => file==='structure.bin' ? base : new ArrayBuffer(32);
    await assert.rejects(source.at(0,1),/不完整/);
    assert.equal(source.cached(0,1),false);
    source.bytes = bytes;
    assert.equal((await source.at(0,0)).y,273);
    source.close();
    assert.equal(source.cached(0,1),false);
});
