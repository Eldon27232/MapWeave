// SPDX-License-Identifier: GPL-3.0-only
import {SIDE} from './columns.js';

// One 4-byte instanced attribute per map column. An orthographic view only
// sees three faces of a box, even when the camera is below the map.
const vertex = `#version 300 es
precision highp float;
precision highp int;
layout(location=0) in uvec4 cell;
uniform sampler2D palette;
uniform int width;
uniform float stepXZ, limitY;
uniform vec2 originXZ;
uniform vec3 center, right, up, eye;
uniform vec2 scale, offset;
uniform float depthScale;
flat out vec3 color;
out vec2 uv;

void main() {
    float y = float(cell.x + 256u * cell.y);
    float bottom = y + 1.0 - float(cell.w);
    float height = min(limitY, y) + 1.0 - bottom;
    if (height <= 0.0 || cell.w == 0u) {
        gl_Position = vec4(0.,0.,2.,1.);
        return;
    }
    int face = gl_VertexID / 4;
    vec2 corner = vec2(gl_VertexID & 1, (gl_VertexID >> 1) & 1);
    vec3 front = step(vec3(0.0), eye);
    vec3 local;
    float light;
    if (face == 0) {
        local = vec3(corner.x, front.y, corner.y);
        light = eye.y >= 0.0 ? 1.0 : 0.48;
    } else if (face == 1) {
        local = vec3(front.x, corner.y, corner.x);
        light = eye.x < 0.0 ? 0.80 : 0.65;
    } else {
        local = vec3(corner.x, corner.y, front.z);
        light = eye.z > 0.0 ? 0.74 : 0.61;
    }
    // X/Z can be subsampled for large maps. Heights and water depths
    // remain exact; there is no skirt filling air below a floating block.
    vec2 grid = vec2(gl_InstanceID % width, gl_InstanceID / width);
    vec2 start = originXZ + grid * stepXZ;
    vec2 span = min(vec2(stepXZ), 2.0 * center.xz - start);
    vec3 p = vec3(start.x, bottom, start.y)
           + local * vec3(span.x, height, span.y) - center;
    gl_Position = vec4(vec2(dot(p,right), dot(p,up)) * scale + offset,
                        -dot(p,eye) * depthScale, 1.0);
    color = texelFetch(palette, ivec2(int(cell.z), 0), 0).rgb * light;
    uv = corner * vec2(1.0, face == 0 ? 1.0 : height);
}`;

const fragment = `#version 300 es
precision highp float;
flat in vec3 color;
in vec2 uv;
out vec4 pixel;
void main() {
    // Fade face details out when the blocks are too small to resolve.
    vec2 size = 1.0 / max(fwidth(uv), vec2(0.00001));
    float visible = smoothstep(5.0, 18.0, min(size.x, size.y));
    vec2 f = fract(uv);
    vec2 edge = min(f, 1.0 - f) * size;
    float rim = 1.0 - smoothstep(0.0, 1.05, min(edge.x, edge.y));
    vec2 tile = fract(floor(f * 8.0) * vec2(0.1031, 0.11369));
    tile += dot(tile, tile.yx + 19.19);
    float grain = fract((tile.x + tile.y) * tile.x) - 0.5;
    pixel = vec4(color * (1.0 + visible * (grain * 0.052 - rim * 0.23)), 1.0);
}`;

function build(gl, data, colors, detail) {
    const program = gl.createProgram();
    try {
        for (const [type, source] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]]) {
            const shader = gl.createShader(type);
            gl.shaderSource(shader, source);
            gl.compileShader(shader);
            gl.attachShader(program, shader);
            gl.deleteShader(shader);
            if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
                throw new Error('三维着色器编译失败 ' + gl.getShaderInfoLog(shader));
            }
        }
        gl.linkProgram(program);
        if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
            throw new Error('三维着色器链接失败 ' + gl.getProgramInfoLog(program));
        }
    } catch (e) {
        gl.deleteProgram(program);
        throw e;
    }
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    const cells = gl.createBuffer(), indices = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, cells);
    // The base mesh is immutable. Reserve a bounded bank for visible full-
    // resolution pages; moving the camera only uploads newly visible pages.
    gl.bufferData(gl.ARRAY_BUFFER, data.byteLength + (detail ? PAGE_BYTES * MAX_PAGES : 0), gl.DYNAMIC_DRAW);
    gl.bufferSubData(gl.ARRAY_BUFFER, 0, data);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribIPointer(0, 4, gl.UNSIGNED_BYTE, 4, 0);
    gl.vertexAttribDivisor(0, 1);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, indices);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint8Array([
        0,1,2, 2,1,3, 4,5,6, 6,5,7, 8,9,10, 10,9,11
    ]), gl.STATIC_DRAW);
    const texture = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, 256, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, colors);
    gl.enable(gl.DEPTH_TEST);
    gl.clearColor(0, 0, 0, 0);
    gl.useProgram(program);
    const loc = key => gl.getUniformLocation(program, key);
    const uniforms = Object.fromEntries(
        'width stepXZ limitY center right up eye scale offset depthScale originXZ'.split(' ').map(k => [k,loc(k)])
    );
    gl.uniform1i(loc('palette'), 0);
    return {
        uniforms,
        cells,
        dispose() {
            gl.useProgram(null);
            gl.bindVertexArray(null);
            gl.deleteVertexArray(vao);
            gl.deleteTexture(texture);
            gl.deleteBuffer(cells);
            gl.deleteBuffer(indices);
            gl.deleteProgram(program);
        }
    };
}

const PAGE_BYTES = SIDE * SIDE * 4;
const MAX_PAGES = 64; // at most 1,048,576 visible columns, including padding

// Reorder once so that whole offscreen regions can be skipped without
// changing the original row-major cache format, even on 0.6 previews.
function packBase({width, length, overview, step}) {
    const w = Math.ceil(width / step), l = Math.ceil(length / step);
    const data = new Uint8Array(overview.length), pages = [];
    let offset = 0;
    for (let row = 0; row < l; row += SIDE) {
        const rows = Math.min(SIDE, l - row);
        for (let col = 0; col < w; col += SIDE) {
            const stride = Math.min(SIDE, w - col);
            pages.push({x: col * step, z: row * step, offset, stride, count: rows * stride});
            for (let i = row; i < row + rows; i++) {
                const start = (i * w + col) * 4;
                data.set(overview.subarray(start, start + 4 * stride), offset);
                offset += stride * 4;
            }
        }
    }
    return {data, pages};
}

/** Render the solved columns at overview or exact resolution, never both. */
export function createRelief(canvas, columns, palette, {onZoom, onDetail, onTop, focus}) {
    const {width: w, height: h, length: l, step} = columns;
    const {data, pages} = packBase(columns);
    const colors = new Uint8Array(256*4);
    for (const [code, hex] of Object.entries(palette)) {
        if (!hex) continue;
        const rgb = parseInt(hex.replace('#',''),16);
        colors[4*code] = rgb >> 16;
        colors[4*code + 1] = rgb >> 8;
        colors[4*code + 2] = rgb;
        colors[4*code + 3] = 255;
    }
    const gl = canvas.getContext('webgl2', {alpha:true, depth:true, antialias:true});
    if (!gl) throw new Error('当前显卡或浏览器不支持 WebGL 2，请启用硬件加速后再看三维结构');
    const detailAvailable = step > 1 && !columns.legacy;
    let scene = build(gl, data, colors, detailAvailable);
    const dimensions = [w, h, l];
    const startYaw = -0.12, startPitch = 1.30;
    let yaw = startYaw, pitch = startPitch, layer = h-1;
    let panX = 0, panY = 0, mag = 1, frame = 0, drag = null;
    let closed = false;
    let pivot = [0, 0, 0];
    const dot = (a,b) => a[0]*b[0] + a[1]*b[1] + a[2]*b[2];
    const clamp = (x, min, max) => Math.max(min, Math.min(max, x));
    function basis(a, b) {
        const x = Math.sin(a), z = Math.cos(a), c = Math.cos(b), s = Math.sin(b);
        return [[z,0,-x], [-x*s,c,-z*s], [x*c,s,z*c]];
    }
    const [fitW, fitH] = basis(startYaw, startPitch).map(axis =>
        axis.reduce((sum, v, i) => sum + Math.abs(v)*dimensions[i], 0));
    const depth = 1.9 / Math.hypot(...dimensions);
    const baseScale = (cw, ch) => .935 * Math.min(cw / fitW, Math.max(ch-85, 1) / fitH);

    // Limit concurrent disk reads and discard stale demand after a pan.
    // Until every visible page is ready, show only the labeled overview:
    // mixing overview and exact cells would leave seams at grazing angles.
    let wanted = new Map(), failed = false;
    const inflight = new Set(), slots = new Map();
    function requestPages() {
        if (closed || failed) return;
        for (const [id, page] of wanted) {
            if (inflight.size >= 6) break;
            if (page.data || inflight.has(id)) continue;
            inflight.add(id);
            columns.chunk(id).then(bytes => {
                if (wanted.has(id)) wanted.get(id).data = bytes;
            }).catch(() => { failed = true }).finally(() => {
                inflight.delete(id);
                if (closed) return;
                if (failed || [...wanted.values()].every(p => p.data)) update();
                else requestPages();
            });
        }
    }
    function selectPages(base, visible) {
        const next = new Map(), size = SIDE * step;
        if (detailAvailable && !failed) {
            scan: for (const p of base) {
                for (let z = p.z; z < Math.min(p.z + size, l); z += SIDE) {
                    for (let x = p.x; x < Math.min(p.x + size, w); x += SIDE) {
                        if (!visible(x, z, SIDE)) continue;
                        if (next.size >= MAX_PAGES) {
                            next.clear();
                            break scan;
                        }
                        const id = z / SIDE * columns.stride + x / SIDE;
                        next.set(id, wanted.get(id) ?? {x, z, stride: SIDE, count: SIDE * Math.min(SIDE, l-z)});
                    }
                }
            }
        }
        wanted = next;
        const detail = [...wanted.values()];
        if (detail.length && detail.every(p => p.data)) {
            // Retain GPU slots that are still visible instead of re-uploading
            // the entire viewport on each drag or change of the cutoff layer.
            for (const id of slots.keys()) if (!wanted.has(id)) slots.delete(id);
            const used = new Set(slots.values());
            let slot = 0;
            for (const [id, p] of wanted) {
                if (slots.has(id)) p.offset = data.byteLength + slots.get(id) * PAGE_BYTES;
                else {
                    while (used.has(slot)) slot++;
                    p.offset = data.byteLength + slot * PAGE_BYTES;
                    slots.set(id, slot++);
                    gl.bufferSubData(gl.ARRAY_BUFFER, p.offset, p.data);
                }
            }
            onDetail('逐格结构');
            return {list: detail, resolution: 1};
        }
        requestPages();
        const hint = failed ? ' · 逐格缓存不可用' : detail.length ? ' · 正在加载细节' : '';
        onDetail(step === 1 ? '逐格结构' : '每 ' + step + ' 格采样' + hint);
        return {list: base, resolution: step};
    }
    function render() {
        frame = 0;
        const cw = canvas.clientWidth, ch = canvas.clientHeight;
        if (!cw || !ch || closed || gl.isContextLost()) return;
        const ratio = Math.min(window.devicePixelRatio || 1, 2, 4096 / Math.max(cw,ch));
        const x = Math.round(cw*ratio), y = Math.round(ch*ratio);
        if (canvas.width !== x) canvas.width = x;
        if (canvas.height !== y) canvas.height = y;
        gl.viewport(0, 0, x, y);
        gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
        const [right, up, eye] = basis(yaw, pitch);
        const s = baseScale(cw, ch) * mag;
        const ox = panX - dot(pivot, right) * s, oy = -panY - dot(pivot, up) * s;
        // Project each page's full 3D bounding box. Testing only its ground
        // corners drops tall relief and deep water near the viewport edges.
        function visible(x, z, size) {
            const rx = Math.min(size, w-x)/2, rz = Math.min(size, l-z)/2;
            const dx = x + rx - w/2, dz = z + rz - l/2;
            const intersects = (axis, offset, extent) =>
                Math.abs((axis[0]*dx + axis[2]*dz) * s + offset) <= extent/2 + 1 +
                (Math.abs(axis[0])*rx + Math.abs(axis[1])*h/2 + Math.abs(axis[2])*rz) * s;
            return intersects(right, ox, cw) && intersects(up, oy, ch);
        }
        gl.bindBuffer(gl.ARRAY_BUFFER, scene.cells);
        const {list, resolution} = selectPages(pages.filter(p => visible(p.x, p.z, SIDE*step)), visible);
        const u = scene.uniforms;
        gl.uniform1f(u.stepXZ, resolution);
        gl.uniform1f(u.limitY, layer);
        gl.uniform3f(u.center, dimensions[0]/2, h/2, dimensions[2]/2);
        gl.uniform3fv(u.right, right);
        gl.uniform3fv(u.up, up);
        gl.uniform3fv(u.eye, eye);
        gl.uniform2f(u.scale, 2*s/cw, 2*s/ch);
        gl.uniform2f(u.offset, 2*ox/cw, 2*oy/ch);
        gl.uniform1f(u.depthScale, depth);
        for (const p of list) {
            gl.uniform1i(u.width, p.stride);
            gl.uniform2f(u.originXZ, p.x, p.z);
            gl.vertexAttribIPointer(0, 4, gl.UNSIGNED_BYTE, 4, p.offset);
            gl.drawElementsInstanced(gl.TRIANGLES, 18, gl.UNSIGNED_BYTE, 0, p.count);
        }
    }
    function update() {
        if (!closed && !frame) frame = requestAnimationFrame(render);
    }
    function reset() {
        yaw = startYaw;
        pitch = startPitch;
        mag = 1;
        pivot = [0,0,0];
        panX = panY = 0;
        onZoom(100);
        onTop(false);
        update();
    }
    // Move the rotation pivot to the point currently under the centre of
    // the viewport, so a turn after zooming in does not lose the work area.
    function reanchor() {
        const s = baseScale(canvas.clientWidth, canvas.clientHeight)*mag;
        if (!s || (!panX && !panY)) return;
        const [right,up] = basis(yaw,pitch);
        const dx = -panX/s, dy = panY/s;
        if (Math.abs(Math.sin(pitch)) > .05) {
            const dz = -dy/Math.sin(pitch);
            pivot[0] += right[0]*dx + Math.sin(yaw)*dz;
            pivot[2] += right[2]*dx + Math.cos(yaw)*dz;
        } else {
            pivot = pivot.map((n,i) => n+right[i]*dx+up[i]*dy);
        }
        panX = panY = 0;
    }
    function toggleTop() {
        reanchor();
        const top = pitch !== Math.PI/2 || yaw !== 0;
        yaw = top ? 0 : startYaw;
        pitch = top ? Math.PI/2 : startPitch;
        onTop(top);
        update();
    }
    function zoom(factor, x=0, y=0) {
        if (!Number.isFinite(factor) || factor <= 0) return;
        const next = clamp(mag * factor, 0.10, 256);
        panX = x + (panX - x) * next / mag;
        panY = y + (panY - y) * next / mag;
        mag = next;
        onZoom(Math.round(mag*100));
        update();
    }
    function setLayer(y) {
        layer = clamp(Math.floor(y), -1, h-1);
        update();
    }
    const controller = new AbortController();
    const listen = (name,callback) => canvas.addEventListener(name,callback,
        {signal:controller.signal,passive:false});
    const oldCursor = canvas.style.cursor, oldTouch = canvas.style.touchAction;
    canvas.style.cursor = 'grab';
    canvas.style.touchAction = 'none';
    listen('pointerdown', e => {
        if (drag || e.button > 2) return;
        e.preventDefault();
        canvas.setPointerCapture(e.pointerId);
        drag = {id:e.pointerId, x:e.clientX, y:e.clientY, move:e.button !== 0 || e.shiftKey};
        if (!drag.move) reanchor();
        canvas.style.cursor = 'grabbing';
    });
    listen('pointermove', e => {
        if (e.pointerId !== drag?.id) return;
        const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
        drag.x = e.clientX;
        drag.y = e.clientY;
        if (drag.move) {
            panX += dx;
            panY += dy;
        } else {
            yaw -= dx * 0.007;
            pitch = clamp(pitch + dy * 0.007, -Math.PI/2, Math.PI/2);
            onTop(pitch === Math.PI/2 && yaw === 0);
        }
        update();
    });
    listen('lostpointercapture', e => {
        if (drag?.id !== e.pointerId) return;
        drag = null;
        canvas.style.cursor = 'grab';
    });
    listen('contextmenu', e => e.preventDefault());
    listen('dblclick', reset);
    listen('wheel', e => {
        e.preventDefault();
        const rect = canvas.getBoundingClientRect();
        const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? rect.height : 1;
        zoom(Math.exp(clamp(-e.deltaY*unit*0.0016,-1,1)),
             e.clientX-rect.left-rect.width/2, e.clientY-rect.top-rect.height/2);
    });
    listen('webglcontextlost', e => e.preventDefault());
    listen('webglcontextrestored', () => {
        scene = build(gl,data,colors,detailAvailable);
        slots.clear();
        update();
    });
    function destroy() {
        if (closed) return;
        closed = true;
        wanted.clear();
        cancelAnimationFrame(frame);
        controller.abort();
        if (drag && canvas.hasPointerCapture(drag.id)) canvas.releasePointerCapture(drag.id);
        canvas.style.cursor = oldCursor;
        canvas.style.touchAction = oldTouch;
        scene.dispose();
        gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    }
    reset();
    if (focus) {
        pivot = [focus.x + .5 - w/2, (focus.y ?? h/2) - h/2, focus.z + .5 - l/2];
        zoom(focus.pixels / baseScale(canvas.clientWidth, canvas.clientHeight));
    }
    return {reset, zoom, resize:update, destroy, setLayer, toggleTop};
}
