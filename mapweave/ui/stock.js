// SPDX-License-Identifier: GPL-3.0-only
import {icon} from './icons.js';
const BOX = 27 * 64, CHEST = 54, LIMIT=1e10;
export function unpackStock(n) {
    return [Math.floor(n/(BOX*CHEST)),Math.floor(n/BOX)%CHEST,Math.floor(n/64)%27,n%64];
}
export function packStock(amounts) {
    if (!amounts.every(v=>Number.isInteger(v)&&v>=0&&v<=LIMIT)) return null;
    const [chests,boxes,stacks,items]=amounts;
    const value=(chests*CHEST+boxes)*BOX+stacks*64+items;
    return value<=LIMIT?value:null;
}
const fmt = n => n.toLocaleString('en-US');
const $ = id => document.getElementById(id);

// In particular, the complete ID blue_terracotta must not also change
// light_blue_terracotta during a bulk price operation.
export function materialMatcher(materials, text) {
    const q = text.trim().toLowerCase().replace(/^minecraft:/,'');
    const exact = materials.find(m => m.id === q || m.name === q);
    return exact ? m => m.id === exact.id : m => m.id.includes(q) || m.name.includes(q);
}

// Reserve is a percentage added to the raw count, not a loss probability.
// Work in integer per-mille; ceil(100 * 1.1) can otherwise produce 111.
export function stockPlan(counts, percent, inventory={}) {
    const extra = Math.round(percent * 10);
    const rows = counts.map(({m,n}) => {
        const target = n + Math.ceil(n * extra / 1000);
        const prepared=inventory[m.id]??0;
        const missing=Math.max(0,target-prepared),excess=Math.max(0,prepared-target);
        const boxes = Math.ceil(missing / BOX);
        return {m,n,target,prepared,missing,excess,boxes,chests:Math.floor(boxes/CHEST),loose:boxes%CHEST};
    });
    const sum = key => rows.reduce((s,row) => s+row[key],0);
    return {rows, total:sum('n'), target:sum('target'), missing:sum('missing'), boxes:sum('boxes')};
}

export function stockTable(rows, percent) {
    return [['方块 ID','材料','实际用量','加备比例','加备后','已备','尚缺','超备','还需盒数','整箱盒','余盒','满盒装载量','满盒超出缺口'],
        ...rows.map(({m,n,target,prepared,missing,excess,boxes,chests,loose}) =>
            ['minecraft:'+m.id,m.name,n,percent+'%',target,prepared,missing,excess,boxes,chests,loose,boxes*BOX,boxes*BOX-missing])
    ].map(row => row.join('\t')).join('\r\n');
}

export function setupStock(chip, getMaterials, changed) {
    const search = $('stockSearch'), reserve = $('reserve'), copy = $('copyStock');
    const message = $('stockMessage'), manual = $('manualStockCopy');
    const only=$('onlyMissing'),list=$('counts');
    let data, visible,inventory={},percent=0;
    function load(saved={}) {
        inventory={};
        for(const m of getMaterials()) {
            const n=saved?.inventory?.[m.id];
            if (Number.isInteger(n) && n>0 && n<=1e10) inventory[m.id]=n;
        }
        const p=saved?.percent;
        percent=Number.isFinite(p) && p>=0 && p<=100?Math.round(p*10)/10:0;
        reserve.value=percent;
    }
    const session=()=>({percent,inventory:{...inventory}});
    const plan=current=>stockPlan(current.counts,percent,inventory);

    function update(editing=null) {
        const valid = reserve.validity.valid && (!editing || editing.validity.valid);
        const q = search.value.trim();
        const matches = materialMatcher(getMaterials(),q);
        const shortage=only.checked ? new Set(plan(data).rows.filter(row=>row.missing).map(row=>row.m.id)) : null;
        const subset = data.counts.filter(({m}) => matches(m) && (!shortage || shortage.has(m.id)));
        const {rows,total,target,boxes} = stockPlan(subset,percent,inventory);
        visible = rows;
        manual.hidden = true;
        message.classList.toggle('formError',!valid);
        message.textContent = !reserve.validity.valid ? '加备比例为 0 至 100%，最多一位小数' :
            !valid ? '已备数量应为 0 至 100 亿的整数' :
            q || shortage ? '合计与复制仅含筛选结果：'+rows.length+' / '+data.counts.length+' 种' :
            '共 '+rows.length+' 种材料，含北侧辅助行';
        copy.disabled = !valid || !rows.length;
        const stat = (label,n) => '<div>'+label+'<strong>'+n+'</strong></div>';
        $('totals').innerHTML = stat('实际用量',fmt(total)+' 个') +
            stat('加备后',valid ? fmt(target)+' 个' : '—') +
            stat('还需装盒',valid ? fmt(boxes)+' 盒' : '—') +
            stat('合计装箱',valid ? fmt(Math.floor(boxes/CHEST))+' 箱盒 '+boxes%CHEST+' 盒' : '—');
        function paint(el,row) {
            const {missing,excess,boxes,chests,loose}=row;
            el.classList.toggle('enough',valid && !missing);
            el.children[4].textContent=valid ? (missing?fmt(missing):'已备齐') : '—';
            el.children[4].title=excess?'多备 '+fmt(excess)+' 个':'';
            el.children[5].title=valid?'满盒装载 '+fmt(boxes*BOX)+' 个，多出 '+fmt(boxes*BOX-missing)+' 个':'';
            el.children[5].textContent=valid?fmt(boxes)+' 盒':'—';
            el.children[6].textContent=valid?(chests?fmt(chests)+' 箱盒 ':'')+loose+' 盒':'—';
        }
        if (editing) {
            const el=editing.closest('.item');
            paint(el,plan(data).rows.find(row=>row.m.id===editing.dataset.id));
            return;
        }
        list.innerHTML = rows.map(({m,n,target,prepared}) =>
            '<div class="item stockRow"><div class="row">'+chip(m)+'<span>'+m.name+'<small>'+m.id+'</small></span></div>'+
            '<span>'+fmt(n)+'</span><span>'+(valid?fmt(target):'—')+'</span>'+
            '<div class="stockInput"><input aria-label="'+m.name+' 已备个数" data-id="'+m.id+'" type="number" min="0" max="10000000000" step="1" placeholder="0" value="'+(prepared||'')+'">'+
            '<button data-pack="'+m.id+'" aria-label="'+m.name+' 按容器录入" title="按箱盒、盒、组、个录入">'+icon('blocks')+'</button></div>'+
            '<span></span><span class="boxes"></span><span></span></div>'
        ).join('') || '<div id="stockEmpty">没有符合条件的材料</div>';
        rows.forEach((row,i)=>paint(list.children[i],row));
    }
    const packFields=[...$('packFields').querySelectorAll('input')];
    let packing;
    function packSummary() {
        const amount=packStock(packFields.map(f=>f.validity.valid?+f.value:NaN));
        $('packApply').disabled=amount===null;
        $('packSummary').classList.toggle('formError',amount===null);
        $('packSummary').textContent=amount===null?'请填写非负整数，合计不超 100 亿个':
            '已备 '+fmt(amount)+' 个　·　'+(amount>=packing.target?'已备齐，多出 '+fmt(amount-packing.target):'还缺 '+fmt(packing.target-amount))+' 个';
        return amount;
    }
    list.onclick=e=>{
        const id=e.target.closest('[data-pack]')?.dataset.pack;
        if (!id || !reserve.reportValidity()) return;
        packing=visible.find(r=>r.m.id===id);
        if (!packing) return;
        $('packTitle').textContent=packing.m.name+' · 已备数量';
        unpackStock(packing.prepared).forEach((v,i)=>packFields[i].value=v || '');
        packSummary();$('packDlg').showModal();packFields[0].select();
    };
    $('packClear').onclick=()=>{packFields.forEach(f=>f.value='');packSummary()};
    $('packForm').oninput=packSummary;
    $('packForm').onsubmit=e=>{
        e.preventDefault();
        const n=packSummary();
        if (n===null) return;
        if (n>0) inventory[packing.m.id]=n;
        else delete inventory[packing.m.id];
        $('packDlg').close();update();changed();
    };
    reserve.oninput = () => {
        if (reserve.validity.valid) {percent=+reserve.value;changed()}
        update();
    };
    list.oninput = e=>{
        const field=e.target;
        if (!field.dataset.id) return;
        if (field.validity.valid) {
            if (+field.value) inventory[field.dataset.id]=+field.value;
            else delete inventory[field.dataset.id];
            changed();
        }
        update(field);
    };
    list.addEventListener('focusout',e=>{
        if (!e.target.dataset.id || !list.contains(e.target)) return;
        if (!e.target.validity.valid) {
            e.target.value=inventory[e.target.dataset.id]||'';
            update(e.target);
        }
        if (only.checked && e.target.closest('.item')?.classList.contains('enough')) {
            e.target.closest('.item').remove();
            if (!visible.length) update();
        }
    });
    only.onchange = () => {update();list.scrollTop=0};
    search.oninput = () => { update(); $('counts').scrollTop = 0 };
    copy.onclick = async () => {
        const text = stockTable(visible,+reserve.value);
        const count = visible.length;
        try {
            await navigator.clipboard.writeText(text);
            message.textContent = '已复制 '+count+' 种材料，可粘贴到表格中';
        } catch {
            // Some WebView2 policies deny clipboard access; keep a manual
            // path without requesting a broader host permission.
            manual.hidden = false;
            manual.value = text;
            manual.select();
            message.textContent = '请按 Ctrl+C 复制已选中的备货表';
        }
    };
    function show(current,filter='') {
        data = current;
        const {report:r,counts} = data;
        $('stockMode').textContent = r.mode+'　·　'+r.schematic_xyz.join(' × ')+' 方块';
        const audit = $('audit');
        audit.open = false;
        const details = [
            (current.demo?'预生成示例':r.backend.toUpperCase()+' · '+r.seconds.total.toFixed(2)+' s')+
                '　平均色差 '+r.mean_oklab_distance_x100.toFixed(2)+' (OKLab × 100)　逐格回放偏差 '+fmt(r.tone_mismatches),
            '含水树叶 '+fmt(r.waterlogged_leaves)+' 片，按方块计入备货，非水桶数。'
        ];
        if (r.cdbs?.passes) {
            const c = r.cdbs;
            details.push('CDBS '+fmt(c.passes)+' 轮　整组 '+fmt(c.group_recolors)+'　交换 '+fmt(c.swaps)+
                '　单点 '+fmt(c.replacements)+'　双点 '+fmt(c.pair_recolors));
        }
        const costs = r.settings.costs ?? {};
        if (Object.keys(costs).length) {
            const cost = counts.reduce((s,{m,n}) => s + n * (costs[m.id] ?? costs['minecraft:'+m.id] ?? 1),0);
            details.push('按生成时单价估算，总成本约 '+fmt(cost)+'（不含额外备货）。');
        }
        audit.querySelector('div').textContent = details.join('\n');
        only.checked=false;
        search.value = filter;
        reserve.value=percent;
        update();
        $('statsDlg').showModal();
        $('counts').scrollTop = 0;
        if (filter) list.querySelector('input')?.focus();
    }
    return {show,load,session,plan};
}
