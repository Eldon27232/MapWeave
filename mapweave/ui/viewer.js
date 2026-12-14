// SPDX-License-Identifier: GPL-3.0-only
import {createRelief} from './relief.js';
import {Columns, SIDE} from './columns.js';
import {factor,shadowTag} from './model.js';

const $ = id => document.getElementById(id);
const surface = $('surface'), sheet = $('sheet'), area = $('canvasArea');
const lines = $('lines'), preview = $('preview'), before = $('before');
const divider = $('divider'), overview = $('overview'), distance = $('distance');
const clamp = (n,lo,hi) => Math.min(hi,Math.max(lo,n));
const fmt = n => n.toLocaleString('en-US');
const px = n => n + 'px';

// Retain a single native-size surface per displayed megapixel image.
// Otherwise Chromium may repeatedly decode/re-upload a large hidden PNG
// while the crop is changing. Never allocate zoom-sized backing stores.
const textures = new WeakMap();
function texture(image) {
    const cached = textures.get(image);
    if (cached) return cached;
    const {naturalWidth:w,naturalHeight:h} = image;
    if (w*h < 1048576 || w*h > 16777216 || Math.max(w,h)>8192 ||
        typeof OffscreenCanvas === 'undefined') return image;
    const layer = new OffscreenCanvas(w,h);
    const ctx = layer.getContext('2d');
    if (!ctx) return image;
    ctx.drawImage(image,0,0);
    layer.addEventListener('contextlost', () => {
        if (textures.get(image) === layer) textures.delete(image);
    });
    textures.set(image,layer);
    return layer;
}
function release(image) {
    const layer = textures.get(image);
    if (layer) {textures.delete(image); layer.width = 0}
    image.removeAttribute('src');
}

// Only the viewport is rasterized, even when a single map pixel covers
// dozens of screen pixels. Cropping at integer source pixels keeps nearest
// sampling aligned while moving both images underneath the divider.
function drawImage(ctx, image, box, from, to, smooth) {
    const sx = box.w / image.naturalWidth, sy = box.h / image.naturalHeight;
    const x = Math.max(0, Math.floor((from - box.x) / sx) - 1);
    const y = Math.max(0, Math.floor(-box.y / sy) - 1);
    const w = Math.min(image.naturalWidth, Math.ceil((to - box.x) / sx) + 1) - x;
    const h = Math.min(image.naturalHeight, Math.ceil((box.vh - box.y) / sy) + 1) - y;
    if (w <= 0 || h <= 0 || from >= to) return;
    ctx.save();
    ctx.beginPath();
    ctx.rect(from, 0, to - from, box.vh);
    ctx.clip();
    ctx.imageSmoothingEnabled = smooth || sx * box.dpr < .999999;
    ctx.imageSmoothingQuality = 'medium';
    // WebView2 can sample a scaled canvas with just four neighbouring
    // texels. For strong minification let its image decoder build the
    // filtered levels from the original instead of aliasing map noise.
    const source = sx * box.dpr < .5 ? image : texture(image);
    ctx.drawImage(source, x, y, w, h, box.x + x*sx, box.y + y*sy, w*sx, h*sy);
    ctx.restore();
}

function startCanvas(canvas, {vw, vh, dpr}) {
    const w = Math.round(vw*dpr), h = Math.round(vh*dpr);
    if (canvas.width !== w) canvas.width = w;
    if (canvas.height !== h) canvas.height = h;
    const ctx = canvas.getContext('2d');
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, vw, vh);
    return ctx;
}

export function setupViewer(palette, notify, preferences, savePreferences, onTile) {
    let input, result, variants, columns, tiles, view = 'original';
    let w, h, vw, vh, cx, cz, scale, fit, fitMode = true;
    let compare = false, split = .5, grid = false, scene, drag;
    let frame = 0, serial = 0, ready = false, messageTimer;
    let hoverFrame = 0, pointer;
    let pinned = false, point, pointTimer, selected, miniSource = '';
    let currentBox, leftEdge, rightEdge, boundary;
    let built, savedGrid, prior=[];
    const rgb=Object.fromEntries(Object.entries(palette).map(([id,color])=>
        [id,color.slice(1).match(/../g).map(pair=>parseInt(pair,16))]));
    const is3d = () => view === 'relief';
    const paired = () => compare && !is3d() && view !== 'original';
    const zoomLabel = n => $('zoom').textContent = n + '%';

    function remember() {
        if (!result) return;
        Object.assign(preferences, {view, grid:savedGrid??grid, compare});
        savePreferences();
    }
    function message(text = '') {
        clearTimeout(messageTimer);
        $('previewMessage').hidden = !text;
        $('previewMessage').textContent = text;
    }
    function resize() {
        if (!input) return;
        if (scene) { scene.resize(); return }
        if (is3d()) return;
        vw = area.clientWidth;
        vh = area.clientHeight;
        fit = Math.max(.000001, Math.min((vw-78)/w, (vh-126)/h));
        if (fitMode) scale = fit;
        schedule();
    }
    function box() {
        const dpr = window.devicePixelRatio || 1;
        const left = vw/2, top = vh/2 - 4;
        const pad = Math.max(0, Math.min(55, vw/2, vh/2));
        cx = clamp(cx, (pad-left)/scale, w+(left-pad)/scale);
        cz = clamp(cz, (top-vh+pad)/scale, h+(top-pad)/scale);
        const align = n => Math.round(n*dpr) / dpr;
        return {x:align(left-cx*scale), y:align(top-cz*scale), w:w*scale, h:h*scale, scale,vw,vh,dpr};
    }
    function setZoom(next, x=0, y=0) {
        if (!input || is3d() || !scale) return;
        next = clamp(next, Math.min(1, fit*.10), Math.max(64, fit*2));
        cx += x*(1/scale - 1/next);
        cz += y*(1/scale - 1/next);
        scale = next;
        fitMode = false;
        schedule();
    }
    function zoom(factor) {
        if (scene) scene.zoom(factor);
        else setZoom(scale*factor);
    }
    function actual() {
        if (is3d()) scene?.reset();
        else if (ready) setZoom(preview.naturalWidth/w/(window.devicePixelRatio || 1));
    }
    function reset() {
        if (!input) return;
        if (is3d()) { scene?.reset(); return }
        cx = w/2; cz = h/2;
        fitMode = true;
        split = .5;
        if (savedGrid===undefined) selected = null;
        clearPoint();
        resize();
    }
    function schedule() {
        if (!frame) frame = requestAnimationFrame(draw);
    }
    function draw() {
        frame = 0;
        if (!ready || is3d() || !vw || !vh) return;
        const b = currentBox = box();
        const ctx = startCanvas(sheet, b);
        leftEdge = Math.max(0, b.x);
        rightEdge = Math.min(vw, b.x+b.w);
        boundary = Math.round((leftEdge+(rightEdge-leftEdge)*split)*b.dpr)/b.dpr;
        const smooth = img => /distance-/.test(img.src) ||
            (!img.src.endsWith('/map.png') && (fitMode || b.w*b.dpr / img.naturalWidth < 2.1));
        drawImage(ctx, preview, b, paired()?boundary:0, vw, smooth(preview));
        if (paired()) {
            drawImage(ctx, before, b, 0, boundary, smooth(before));
            placeDivider(b);
        }
        drawGrid();
        drawOverview(b);
        const pct = 100*b.w*b.dpr/preview.naturalWidth;
        zoomLabel(+pct.toFixed(pct < 1 ? 2 : pct < 100 ? 1 : 0));
        $('zoom').title = '当前图层 ' + preview.naturalWidth + ' × ' + preview.naturalHeight +
            ' px · 点按显示实际像素 · 1';
    }
    function placeDivider(b) {
        const top = Math.max(0,b.y), bottom = Math.min(vh,b.y+b.h);
        Object.assign(divider.style, {left:px(boundary), top:px(top), height:px(bottom-top)});
        divider.setAttribute('aria-valuenow', Math.round(split*100));
        const labelY = Math.max(top+10, 58);
        const label = (el, space, style) => {
            el.hidden = labelY+28 > bottom || space < el.textContent.length*13+43;
            Object.assign(el.style, style, {top:px(labelY)});
        };
        label($('beforeLabel'), boundary-leftEdge, {left:px(leftEdge+11)});
        label($('afterLabel'), rightEdge-boundary, {right:px(vw-rightEdge+11)});
    }
    function drawOverview(b) {
        overview.hidden = vw < 590 || vh < 350 || (b.w <= vw && b.h <= vh);
        if (overview.hidden) return;
        const thumb = overview.querySelector('canvas');
        if (miniSource !== preview.src) {
            const s = Math.min(152/w, 102/h);
            thumb.width = Math.max(1, Math.round(w*s));
            thumb.height = Math.max(1, Math.round(h*s));
            const ctx = thumb.getContext('2d');
            ctx.imageSmoothingQuality = 'medium';
            ctx.drawImage(preview, 0, 0, thumb.width, thumb.height);
            miniSource = preview.src;
        }
        const x = clamp(-b.x/b.w,0,1), y = clamp(-b.y/b.h,0,1);
        Object.assign(overview.querySelector('div').style, {
            left:x*100+'%', top:y*100+'%',
            width:(clamp((vw-b.x)/b.w,0,1)-x)*100+'%',
            height:(clamp((vh-b.y)/b.h,0,1)-y)*100+'%'
        });
    }
    function panOverview(e) {
        if (!ready || !overview.hasPointerCapture(e.pointerId)) return;
        const rect = overview.getBoundingClientRect();
        cx = w * clamp((e.clientX-rect.left)/rect.width,0,1);
        cz = h * clamp((e.clientY-rect.top)/rect.height,0,1);
        schedule();
    }
    overview.onpointerdown = e => {
        if (e.button !== 0) return;
        overview.setPointerCapture(e.pointerId);
        panOverview(e);
    };
    overview.onpointermove = panOverview;

    // Map coordinates begin at the first image row. Only the structure and
    // projection readout include the extra north row.
    function tileAt(x, y) {
        const col = Math.floor(x/SIDE), row = Math.floor(y/SIDE);
        return {row:row+1, col:col+1, key:(row+1)+'-'+(col+1),
            x:col*SIDE, y:row*SIDE, w:Math.min(SIDE,w-col*SIDE), h:Math.min(SIDE,h-row*SIDE)};
    }
    function drawGrid() {
        if (!grid || !result || !currentBox || is3d()) return;
        const b = currentBox;
        const ctx = startCanvas(lines, b);
        const visible = Math.max(1, Math.ceil(9/(SIDE*scale)));
        const startX = Math.max(0, Math.floor(-b.x/scale/SIDE));
        const startY = Math.max(0, Math.floor(-b.y/scale/SIDE));
        const endX = Math.min(Math.ceil(w/SIDE), Math.ceil((vw-b.x)/scale/SIDE));
        const endY = Math.min(Math.ceil(h/SIDE), Math.ceil((vh-b.y)/scale/SIDE));
        ctx.save();
        ctx.beginPath();
        ctx.rect(b.x,b.y,b.w,b.h);
        ctx.clip();
        if (built?.size) {
            const cols=result.report.map_tiles[0],size=SIDE*scale;
            ctx.fillStyle='#39da9a65';
            for(let j=startY;j<endY;j++) for(let i=startX;i<endX;i++) {
                if (built.has(j*cols+i)) ctx.fillRect(b.x+i*size,b.y+j*size,size,size);
            }
        }
        const stroke = (x,y,r,d,step) => {
            for(let i=x;i<=r;i+=step) {
                const a = Math.floor(b.x+i*scale)+.5;
                ctx.moveTo(a,0); ctx.lineTo(a,vh);
            }
            for(let j=y;j<=d;j+=step) {
                const a = Math.floor(b.y+j*scale)+.5;
                ctx.moveTo(0,a); ctx.lineTo(vw,a);
            }
        };
        if (scale >= 15) {
            ctx.beginPath();
            stroke(Math.max(0,Math.floor(-b.x/scale)), Math.max(0,Math.floor(-b.y/scale)),
                Math.min(w,(vw-b.x)/scale), Math.min(h,(vh-b.y)/scale), 1);
            ctx.strokeStyle = '#11192350'; ctx.stroke();
        }
        ctx.beginPath();
        stroke(Math.ceil(startX/visible)*visible*SIDE, Math.ceil(startY/visible)*visible*SIDE,
            endX*SIDE,endY*SIDE,visible*SIDE);
        ctx.lineWidth = 3; ctx.strokeStyle = '#070e1770'; ctx.stroke();
        ctx.lineWidth = 1; ctx.strokeStyle = '#fcfffbca'; ctx.stroke();
        ctx.strokeStyle = '#ffffffa0'; ctx.strokeRect(b.x+.5,b.y+.5,b.w-1,b.h-1);
        if (SIDE * scale >= 76) {
            ctx.font = '12px "Segoe UI", sans-serif';
            for (let row = startY; row < endY; row++) {
                for (let col = startX; col < endX; col++) {
                    const t = tileAt(col*SIDE,row*SIDE);
                    const x = b.x+t.x*scale+6, y = b.y+t.y*scale+6;
                    const width = ctx.measureText(t.key).width+11;
                    if (t.w*scale < width+12 || t.h*scale < 29 || y < (paired()?94:54) || y+20 > vh) continue;
                    ctx.fillStyle = '#091216c9'; ctx.fillRect(x,y,width,19);
                    ctx.fillStyle = '#f5f8f7'; ctx.fillText(t.key,x+5,y+14);
                }
            }
        }
        if (selected) {
            ctx.strokeStyle = '#65f8be'; ctx.lineWidth = 2;
            ctx.strokeRect(b.x+selected.x*scale+1,b.y+selected.y*scale+1,
                Math.max(1,selected.w*scale-2),Math.max(1,selected.h*scale-2));
        }
        if (point && (pinned || scale >= 4)) {
            const size = Math.max(6,scale);
            const rect = [b.x+(point.x+.5)*scale-size/2,b.y+(point.y+.5)*scale-size/2,size,size];
            ctx.lineWidth = 3; ctx.strokeStyle = '#101719'; ctx.strokeRect(...rect);
            ctx.lineWidth = 1.5; ctx.strokeStyle = '#94ffd7'; ctx.strokeRect(...rect);
        }
        ctx.restore();
    }
    function clearPoint() {
        cancelAnimationFrame(hoverFrame);
        hoverFrame = 0;
        clearTimeout(pointTimer);
        pinned = false;
        point = null;
        $('probe').hidden = true;
    }
    function probeSummary(t) {
        const info = tiles?.get(t.key);
        $('probeSummary').textContent = info ? fmt(info.blocks)+' 方块 · '+fmt(info.valid_pixels)+' 有效像素' : '';
    }
    function inspect(x,y,lock=false) {
        if (!grid || !result || is3d()) return;
        if (point?.x === x && point.y === y && lock === pinned) return;
        pinned = lock;
        const t = tileAt(x,y);
        const here = point = {x,y,t};
        if (pinned) { selected = t; setTile(t) }
        const z = y+1;
        $('probe').hidden = false;
        $('probeTile').textContent = '地图 '+t.key;
        $('probeSize').textContent = t.w+' × '+t.h;
        $('probeState').textContent = lock ? '已锁定' : '点击锁定';
        probeSummary(t);
        const location = height => $('probePosition').textContent = '相对投影　X '+x+'　Y '+height+'　Z '+z;
        const chip = $('probeBlock').querySelector('b'), name = $('probeBlock').querySelector('span');
        location('…');
        chip.hidden = true;
        name.textContent = '读取方块…';
        clearTimeout(pointTimer);
        // Avoid fetching every crossed page on a quick pointer sweep.
        pointTimer = setTimeout(async () => {
            const cell = await columns.at(x,z).catch(() => null);
            if (point !== here || is3d()) return;
            if (!cell || !cell.depth) {
                location('—');
                name.textContent = '逐格缓存不可用';
                return;
            }
            const mat = result.counts.find(c => c.m.base === (cell.code >> 2))?.m;
            location(cell.depth > 1 ? (cell.y+1-cell.depth)+'…'+cell.y : cell.y);
            chip.style.background = palette[cell.code];
            chip.hidden = false;
            name.textContent = (mat?.name ?? '未知材料') + ' · 色码 ' + cell.code +
                (cell.depth > 1 ? ' · '+cell.depth+' 层' : '');
        }, lock || columns.cached(x,z) ? 0 : 40);
        drawGrid();
    }
    function pick(e) {
        if (!grid || !result || !ready || !currentBox) return;
        const rect = surface.getBoundingClientRect();
        const x = Math.floor((e.clientX-rect.left-currentBox.x)/currentBox.scale);
        const y = Math.floor((e.clientY-rect.top-currentBox.y)/currentBox.scale);
        if (x>=0 && y>=0 && x<w && y<h) return {x,y};
    }
    function track(e,lock) {
        if (pinned && !lock) return;
        const cell = pick(e);
        if (!cell) {
            if (!pinned) { clearPoint(); drawGrid() }
            return;
        }
        const {x,y} = cell;
        inspect(x,y,lock && !(pinned && x===point.x && y===point.y));
    }
    function centerCell(e) {
        const cell = pick(e);
        if (!cell) return;
        const {x,y} = cell;
        cx = x+.5; cz = y+.5;
        setZoom(Math.max(5,scale));
        inspect(x,y,true);
    }
    function setTile(t) {
        $('tileRow').value = t.row;
        $('tileCol').value = t.col;
        $('prevTile').disabled = t.row===1 && t.col===1;
        $('nextTile').disabled = t.row===+$('tileRow').max && t.col===+$('tileCol').max;
        if (selected && result) onTile((t.row-1)*result.report.map_tiles[0]+t.col-1);
    }
    function jump(delta=0) {
        if (!result || !grid || is3d() || !$('tileBox').reportValidity()) return;
        const [cols,rows] = result.report.map_tiles;
        const i = clamp((+$('tileRow').value-1)*cols + +$('tileCol').value-1 + delta,0,rows*cols-1);
        selected = tileAt(i%cols * SIDE, Math.floor(i/cols)*SIDE);
        setTile(selected);
        cx = selected.x + selected.w/2; cz = selected.y + selected.h/2;
        setZoom(Math.min(vw-102,vh-146)/SIDE);
        clearPoint();
        inspect(Math.floor(cx), Math.floor(cz));
        $('locate').focus({preventScroll:true});
    }
    $('tileBox').onsubmit = e => {e.preventDefault(); jump()};
    $('prevTile').onclick = () => jump(-1);
    $('nextTile').onclick = () => jump(1);
    $('tileBox').oninput = () => {
        $('prevTile').disabled = $('nextTile').disabled = !$('tileBox').checkValidity();
    };

    const activeFile = () => view === 'map' ? 'map' : distance.value;
    function referenceOptions() {
        const select = $('reference');
        const previous = select.value;
        select.replaceChildren(new Option(result.report.settings.frame || result.report.settings.tone?'目标图':'原图', 'original'));
        for (const data of variants) {
            const {mode, settings} = data.report;
            const add = (file, text) => {
                if (data === result && file === activeFile()) return;
                select.add(new Option((variants.length > 1 ? mode+' ' : '') + text + shadowTag(data.report),mode+'/'+file));
            };
            add('map','地图像素');
            if (mode !== '1:1') add('mixed','线性混色');
            settings.distances.forEach((d,i) => add('distance-'+(i+1),'距地图 '+d+' 格'));
        }
        for (const [i,ref] of prior.entries()) select.add(new Option(ref.label,'previous/'+i));
        select.value = previous;
        if (select.selectedIndex < 0) select.selectedIndex = 0;
        $('beforeLabel').textContent = select.selectedOptions[0].text;
        $('afterLabel').textContent = (variants.length > 1 ? result.report.mode+' ' : '') +
            (view==='map' ? '地图像素' : distance.selectedOptions[0].text) + shadowTag(result.report);
        if (select.value === 'original') return result.url+'original.png';
        const [mode, file] = select.value.split('/');
        if (mode==='previous') return prior[+file].url+'mixed.png';
        return variants.find(v => v.report.mode === mode).url+file+'.png';
    }
    function controls() {
        const relief = is3d();
        document.querySelectorAll('[data-view]').forEach(b => {
            b.disabled = !result && b.dataset.view !== 'original';
            b.classList.toggle('active', b.dataset.view === view);
            b.setAttribute('aria-pressed', b.dataset.view === view);
        });
        $('compare').disabled = relief || !result;
        $('grid').disabled = relief || !result || savedGrid!==undefined;
        $('distanceBox').hidden = view !== 'mixed';
        $('referenceBox').hidden = !paired();
        $('topView').hidden = $('layerBox').hidden = $('space').hidden = $('instructions').hidden = !relief;
        surface.hidden = relief;
        $('grid').classList.toggle('on',!!result && grid && !relief);
        $('grid').setAttribute('aria-pressed',!!result && grid && !relief);
        lines.hidden = $('tileBox').hidden = !grid || !result || relief;
        $('compare').classList.toggle('on', paired());
        $('compare').setAttribute('aria-pressed',paired());
        divider.hidden = !ready || !paired();
        $('beforeLabel').hidden = $('afterLabel').hidden = true;
        overview.hidden = !ready || relief;
        if (!grid || relief) $('probe').hidden = true;
        if (relief) $('zoom').title = '点按重置三维视角';
    }
    function setLayer() {
        const n = +$('layer').value;
        $('level').textContent = 'Y '+n;
        $('layer').style.setProperty('--progress',(100*n/(+$('layer').max||1))+'%');
        scene?.setLayer(n);
    }
    async function relief(token) {
        $('instructions').querySelector('strong').textContent = '正在载入';
        $('topView').disabled = $('layer').disabled = true;
        const source = await columns.load();
        if (token !== serial) return;
        let focus;
        if (pinned || (!fitMode && scale > fit*1.25)) {
            const x = pinned ? point.x : clamp(Math.floor(cx),0,w-1);
            const z = 1 + (pinned ? point.y : clamp(Math.floor(cz),0,h-1));
            const cell = await source.at(x,z).catch(() => null);
            if (token !== serial) return;
            focus = {x,z,y:cell?.y,pixels:pinned ? Math.max(5,scale) : scale};
        }
        scene = createRelief($('space'),source,palette,{
            focus, onZoom:zoomLabel,
            onTop:active => {
                if ($('topView').getAttribute('aria-pressed') === String(active)) return;
                $('topView').setAttribute('aria-pressed',active);
                $('topView').textContent = active ? '斜视' : '俯视';
            },
            onDetail:text => {
                const el = $('instructions').querySelector('strong');
                if (el.textContent !== text) el.textContent = text;
            }
        });
        const top = source.height-1;
        $('topView').disabled = false;
        $('layer').max = top;
        $('layer').value = top;
        $('layer').disabled = !top;
        setLayer();
        surface.setAttribute('aria-busy','false');
        message();
    }
    async function decode(image, src) {
        if (image.src !== src) { release(image); image.src = src }
        if (!image.complete || !image.naturalWidth) await image.decode();
    }
    async function show(next) {
        if (!input || (!result && next!=='original')) return;
        const token = ++serial;
        scene?.destroy();
        scene = null;
        view = next;
        if (view === 'original') compare = false;
        ready = false;
        surface.setAttribute('aria-busy','true');
        message();
        messageTimer = setTimeout(() => message(is3d() ? '正在载入三维结构…' : '正在载入预览…'),220);
        controls();
        try {
            if (is3d()) {
                await relief(token);
                return;
            }
            resize();
            // Once solved, use the solver's sRGB, white-composited original.
            // This also keeps EXIF orientation and transparent edges in sync.
            const src = !result ? input.url : result.url + (view==='original'?'original':activeFile()) + '.png';
            const jobs = [decode(preview,src)];
            if (paired()) jobs.push(decode(before,referenceOptions()));
            else release(before);
            await Promise.all(jobs);
            if (token !== serial) return;
            ready = true;
            surface.setAttribute('aria-busy','false');
            message();
            sheet.hidden = false;
            divider.hidden = !paired();
            if (grid && point) {
                const p = point; point = null;
                inspect(p.x,p.y,pinned);
            }
            schedule();
        } catch (e) {
            if (token !== serial) return;
            surface.setAttribute('aria-busy','false');
            if (is3d()) {
                notify(e.message);
                show('map');
            } else if (paired() && !before.naturalWidth) {
                compare = false;
                notify('参照图载入失败，已关闭对比');
                show(view);
            } else {
                sheet.hidden = lines.hidden = true;
                clearPoint();
                message('无法载入此预览，请切换图层或重新生成');
            }
        }
    }
    function clear(text='') {
        ++serial;
        ready = false;
        surface.setAttribute('aria-busy','false');
        input = result = null;
        scene?.destroy(); scene = null;
        columns?.close(); columns = null;
        clearPoint();
        currentBox = selected = tiles = null;
        release(preview);
        release(before);
        view = 'original';
        $('zoom').textContent = '—';
        sheet.hidden = true;
        controls();
        message(text);
    }
    function load(source,data,keepView=false,results=[],last=[]) {
        const oldW = w, oldH = h;
        columns?.close();
        if (result && result !== data) {
            release(preview);
            release(before);
        }
        columns = data ? new Columns(data) : null;
        tiles = null;
        const loaded = columns;
        if (loaded && !loaded.legacy) loaded.tiles().then(items => {
            if (loaded !== columns) return;
            tiles = items;
            if (point) probeSummary(point.t);
            if (selected && result) onTile((selected.row-1)*result.report.map_tiles[0]+selected.col-1);
        }).catch(() => {}); // metadata is optional; the image stays usable
        input = source;
        result = data;
        variants = results;
        prior=last;
        document.querySelector('[data-view="original"]').lastChild.textContent=
            result?.report.settings.frame || result?.report.settings.tone ? '目标图' : '原图';
        [w,h] = result?.report.map_pixels ?? [input.w,input.h];
        distance.replaceChildren(new Option('线性混色','mixed'));
        result?.report.settings.distances.forEach((d,i) => distance.add(new Option('距地图 '+d+' 格','distance-'+(i+1))));
        if (result) {
            distance.selectedIndex = 1+result.report.settings.distances.indexOf(preferences.distance);
            [$('tileCol').max,$('tileRow').max] = result.report.map_tiles;
        }
        distance.disabled = distance.length === 1;
        clearPoint();
        selected = currentBox = null;
        sheet.hidden = true;
        if (!keepView) {
            compare = preferences.compare === true;
            grid = preferences.grid === true;
            $('reference').replaceChildren();
            cx = w/2; cz = h/2;
            split = .5;
            fitMode = true;
        } else {
            cx *= w/oldW; cz *= h/oldH;
            scale *= oldW/w;
        }
        if (result) setTile(tileAt(0,0));
        const preferred = ['original','mixed','map','relief'].includes(preferences.view) ? preferences.view : null;
        show(!result ? 'original' : keepView ? view : preferred || (data.report.mode==='1:1'?'map':'mixed'));
    }

    for (const b of document.querySelectorAll('[data-view]')) b.onclick = () => {
        if (view !== b.dataset.view || (!is3d() && !ready)) {show(b.dataset.view); remember()}
    };
    distance.onchange = () => {
        preferences.distance = result.report.settings.distances[distance.selectedIndex-1];
        show('mixed'); remember();
    };
    $('reference').onchange = () => show(view);
    $('layer').oninput = setLayer;
    $('topView').onclick = () => scene?.toggleTop();
    $('compare').onclick = () => {
        compare = !compare;
        if (compare) split = .5;
        show(view === 'original' ? (result.report.mode==='1:1'?'map':'mixed') : view);
        remember();
    };
    $('grid').onclick = () => {
        grid = !grid;
        if (!grid) {clearPoint(); selected = null}
        controls(); schedule(); remember();
    };
    $('tiles').onclick = () => {
        if (is3d()) show('map');
        if (!grid) $('grid').click();
        $('tileRow').focus(); $('tileRow').select();
    };
    $('focus').onclick = () => {
        const on = document.body.classList.toggle('focus');
        $('focus').classList.toggle('on',on);
        $('focus').setAttribute('aria-pressed',on);
    };
    $('more').onclick = () => zoom(1.25);
    $('less').onclick = () => zoom(.8);
    $('fit').onclick = reset;
    $('zoom').onclick = actual;
    surface.ondblclick = e => { if (!e.target.closest('#divider')) reset() };
    surface.onwheel = e => {
        e.preventDefault();
        if (!ready) return;
        const rect = surface.getBoundingClientRect();
        const unit = e.deltaMode===1 ? 16 : e.deltaMode===2 ? rect.height : 1;
        const factor = Math.exp(clamp(-e.deltaY*unit*.0017,-.45,.45));
        setZoom(scale*factor, e.clientX-rect.left-vw/2, e.clientY-rect.top-vh/2+4);
    };
    divider.onkeydown = e => {
        if (!['ArrowLeft','ArrowRight','Home','End'].includes(e.key)) return;
        e.preventDefault();
        split = e.key==='Home' ? 0 : e.key==='End' ? 1 : clamp(split+(e.key==='ArrowLeft'?-.04:.04),0,1);
        schedule();
    };
    surface.onpointerdown = e => {
        if (e.button === 2 && !drag) {centerCell(e); return}
        if (!ready || e.button !== 0 || drag) return;
        drag = {id:e.pointerId,split:!!e.target.closest('#divider'),x:e.clientX,y:e.clientY,cx,cz};
        surface.setPointerCapture(e.pointerId);
        surface.classList.toggle('panning',!drag.split);
        if (drag.split) surface.style.cursor = 'ew-resize';
    };
    surface.oncontextmenu = e => e.preventDefault();
    surface.onpointermove = e => {
        if (!drag) {
            if (ready && grid && result && !pinned) {
                pointer = e;
                if (!hoverFrame) hoverFrame = requestAnimationFrame(() => {
                    hoverFrame = 0;
                    if (!drag) track(pointer,false);
                });
            }
            return;
        }
        if (drag.id !== e.pointerId) return;
        if (drag.split) {
            const x = e.clientX-surface.getBoundingClientRect().left;
            split = clamp((x-leftEdge)/Math.max(1,rightEdge-leftEdge),0,1);
        } else {
            const dx = e.clientX-drag.x, dy = e.clientY-drag.y;
            if (!drag.moved && dx*dx+dy*dy < 9) return;
            drag.moved = true;
            if (!pinned) clearPoint();
            fitMode = false;
            cx = drag.cx-dx/scale;
            cz = drag.cz-dy/scale;
        }
        schedule();
    };
    surface.onpointerup = e => {
        if (drag?.id === e.pointerId && !drag.moved && !drag.split) track(e,true);
    };
    surface.onpointerleave = () => {
        if (!pinned && !drag && (point || hoverFrame)) {clearPoint(); drawGrid()}
    };
    surface.onlostpointercapture = () => {
        drag = null;
        surface.classList.remove('panning');
        surface.style.cursor = '';
    };
    new ResizeObserver(resize).observe(area);
    function construction(on,index) {
        if (on) {
            if (savedGrid===undefined) savedGrid=grid;
            grid=true;
            if (Number.isInteger(index) && result) {
                const cols=result.report.map_tiles[0];
                selected=tileAt(index%cols*SIDE,Math.floor(index/cols)*SIDE);
                setTile(selected);
            }
            if (is3d()) show('map');
        } else if (savedGrid!==undefined) {
            grid=savedGrid;savedGrid=undefined;
            if (!grid) {clearPoint();selected=null}
        }
        controls();schedule();
    }
    function goToTile(row,col) {
        if (!result) return;
        if (is3d()) show('map');
        if (!grid) $('grid').click();
        $('tileRow').value=row;$('tileCol').value=col;
        jump();
    }
    async function columnsAt(x,y) {
        if (!result) return null;
        const active=result,k=factor(active.report.mode),cells=[];
        for(let j=0;j<k;j++) for(let i=0;i<k;i++) cells.push(columns.at(x*k+i,y*k+j+1));
        const values=await Promise.all(cells);
        if (active!==result || !values.every(cell=>cell?.depth && rgb[cell.code])) return null;
        return values.map((cell,i)=>({...cell,rgb:rgb[cell.code],x:x*k+i%k,z:y*k+Math.floor(i/k)+1,
            name:active.counts.find(c=>c.m.base===(cell.code>>2))?.m.name ?? '未知材料'}));
    }
    function locate(x,y,three,id) {
        if (!result) return;
        const k=factor(result.report.mode);
        id??=Math.floor(k/2)*(k+1);
        const u=x*k+id%k,v=y*k+Math.floor(id/k);
        clearPoint();
        grid=true;selected=tileAt(u,v);setTile(selected);
        point={x:u,y:v,t:selected};pinned=true;
        cx=u+.5;cz=v+.5;fitMode=false;scale=Math.max(6,scale);
        show(three?'relief':'map');
    }
    return {load,clear,reset,actual,jump,construction,goToTile,columnsAt,locate,
        codes:(...args)=>columns?.codes(...args),
        marks:set=>{built=set;schedule()},
        selection:()=>selected&&result?(selected.row-1)*result.report.map_tiles[0]+selected.col-1:null,
        tileInfo:(row,col)=>tiles?.get(row+'-'+col)};
}
