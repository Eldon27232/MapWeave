// SPDX-License-Identifier: GPL-3.0-only
const BOX = 27 * 64, CHEST = 54;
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
export function stockPlan(counts, percent) {
    const extra = Math.round(percent * 10);
    const rows = counts.map(({m,n}) => {
        const target = n + Math.ceil(n * extra / 1000);
        const boxes = Math.ceil(target / BOX);
        return {m,n,target,boxes,chests:Math.floor(boxes/CHEST),loose:boxes%CHEST};
    });
    const sum = key => rows.reduce((s,row) => s+row[key],0);
    return {rows, total:sum('n'), target:sum('target'), boxes:sum('boxes')};
}

export function stockTable(rows, percent) {
    return [['方块 ID','材料','实际用量','加备比例','加备后','需备盒数','整箱盒','余盒','满盒装载量','满盒超出加备量'],
        ...rows.map(({m,n,target,boxes,chests,loose}) =>
            ['minecraft:'+m.id,m.name,n,percent+'%',target,boxes,chests,loose,boxes*BOX,boxes*BOX-target])
    ].map(row => row.join('\t')).join('\r\n');
}

export function setupStock(chip, getMaterials) {
    const search = $('stockSearch'), reserve = $('reserve'), copy = $('copyStock');
    const message = $('stockMessage'), manual = $('manualStockCopy');
    let data, visible;

    function update() {
        const valid = reserve.validity.valid;
        const percent = valid ? +reserve.value : 0;
        const q = search.value.trim();
        const matches = materialMatcher(getMaterials(),q);
        const subset = data.counts.filter(({m}) => matches(m));
        const {rows,total,target,boxes} = stockPlan(subset,percent);
        visible = rows;
        manual.hidden = true;
        message.classList.toggle('formError',!valid);
        message.textContent = !valid ? '加备比例为 0 至 100%，最多一位小数' :
            q ? '合计与复制仅含筛选结果：'+rows.length+' / '+data.counts.length+' 种' :
            '共 '+rows.length+' 种材料，含北侧辅助行';
        copy.disabled = !valid || !rows.length;
        const stat = (label,n) => '<div>'+label+'<strong>'+n+'</strong></div>';
        $('totals').innerHTML = stat('实际用量',fmt(total)+' 个') +
            stat('加备后',valid ? fmt(target)+' 个' : '—') +
            stat('分类装盒',valid ? fmt(boxes)+' 盒' : '—') +
            stat('合计装箱',valid ? fmt(Math.floor(boxes/CHEST))+' 箱盒 '+boxes%CHEST+' 盒' : '—');
        $('counts').innerHTML = rows.map(({m,n,target,boxes,chests,loose}) =>
            '<div class="item stockRow"><div class="row">'+chip(m)+'<span>'+m.name+'<small>'+m.id+'</small></span></div>'+
            '<span>'+fmt(n)+'</span><span>'+(valid?fmt(target):'—')+'</span>'+
            '<span class="boxes" title="'+(valid?'满盒装载 '+fmt(boxes*BOX)+' 个，多出 '+fmt(boxes*BOX-target)+' 个':'')+'">'+
            (valid?fmt(boxes)+' 盒':'—')+'</span><span>'+(valid?(chests?fmt(chests)+' 箱盒 ':'')+loose+' 盒':'—')+'</span></div>'
        ).join('') || '<div id="stockEmpty">没有符合条件的材料</div>';
    }
    reserve.oninput = update;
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
    return current => {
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
        search.value = '';
        if (!reserve.validity.valid) reserve.value = 0;
        update();
        $('statsDlg').showModal();
        $('counts').scrollTop = 0;
    };
}
