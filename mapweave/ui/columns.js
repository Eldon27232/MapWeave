// SPDX-License-Identifier: GPL-3.0-only
// Structure caches use projection coordinates. The north reference is Z=0,
// so a 128×128 storage page is NOT the same rectangle as a displayed map.
export const SIDE = 128;
const PAGE_BYTES = SIDE * SIDE * 4;
const CACHE_PAGES = 96;

export class Columns {
    constructor({url, report}) {
        this.url = url;
        [this.width, this.height, this.length] = report.schematic_xyz;
        this.stride = Math.ceil(this.width / SIDE);
        this.abort = new AbortController();
        this.cache = new Map();
        this.pending = new Map();
        this.legacy = /^0\.[0-6]\./.test(report.generator_version);
    }

    async bytes(file) {
        const response = await fetch(this.url + file, {signal: this.abort.signal});
        if (!response.ok) throw Error('结构缓存读取失败');
        return response.arrayBuffer();
    }

    async readBase() {
        const bytes = await this.bytes('structure.bin');
        if (bytes.byteLength < 12) throw Error('三维结构文件不完整');
        const header = new DataView(bytes);
        const w = header.getUint32(0, true), l = header.getUint32(4, true);
        const step = header.getUint32(8, true);
        if (!step || (step & (step - 1)) || w !== Math.ceil(this.width / step) ||
            l !== Math.ceil(this.length / step) || bytes.byteLength !== 12 + 4 * w * l)
            throw Error('三维结构尺寸与投影不符');
        this.step = step;
        this.overview = new Uint8Array(bytes, 12);
        return this;
    }

    load() {
        this.base ??= this.readBase().catch(e => { this.base = null; throw e });
        return this.base;
    }

    // Use one request per visible page, shared by the inspector and WebGL.
    // Only complete, correctly sized chunks may be presented as exact data.
    chunk(id) {
        const hit = this.cache.get(id);
        if (hit) {
            this.cache.delete(id);
            this.cache.set(id, hit);
            return Promise.resolve(hit);
        }
        if (this.pending.has(id)) return this.pending.get(id);
        const request = this.bytes('detail.bin?chunk=' + id).then(bytes => {
            if (bytes.byteLength !== PAGE_BYTES) throw Error('逐格结构数据不完整');
            const data = new Uint8Array(bytes);
            this.cache.set(id, data);
            if (this.cache.size > CACHE_PAGES) this.cache.delete(this.cache.keys().next().value);
            return data;
        }).finally(() => this.pending.delete(id));
        this.pending.set(id, request);
        return request;
    }

    pageId(x, z) {
        return Math.floor(z / SIDE) * this.stride + Math.floor(x / SIDE);
    }

    cached(x, z) {
        return this.step === 1 || this.cache.has(this.pageId(x, z));
    }

    async at(x, z) {
        if (!Number.isInteger(x) || !Number.isInteger(z) ||
            x < 0 || x >= this.width || z < 0 || z >= this.length) return null;
        await this.load();
        let data = this.overview, index = z * this.width + x;
        if (this.step > 1) {
            if (this.legacy) return null; // No nearest-sample substitutions.
            data = await this.chunk(this.pageId(x, z));
            index = (z % SIDE) * SIDE + x % SIDE;
        }
        const i = index * 4;
        return {y: data[i] + data[i+1] * 256, code: data[i+2], depth: data[i+3]};
    }

    // Optional (0.7+) per-map metadata. Older previews retain navigation.
    async tiles() {
        const response = await fetch(this.url + 'tiles.csv', {signal: this.abort.signal});
        if (!response.ok) return null;
        const [header, ...rows] = (await response.text()).trim().split(/\r?\n/);
        const keys = header.replace(/^\uFEFF/, '').split(',');
        const tiles = new Map();
        for (const line of rows) {
            const values = line.split(',').map(Number);
            const item = Object.fromEntries(keys.map((key, i) => [key, values[i]]));
            if (Number.isInteger(item.row) && Number.isInteger(item.column) &&
                Number.isFinite(item.blocks) && Number.isFinite(item.valid_pixels))
                tiles.set(item.row + '-' + item.column, item);
        }
        return tiles;
    }

    close() {
        this.abort.abort();
        this.cache.clear();
    }
}
