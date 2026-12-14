import {icon} from './icons.js';
import {setupViewer} from './viewer.js';
import {setupStock,materialMatcher} from './stock.js';

const $=id=>document.getElementById(id);
const host=window.chrome?.webview;
const fmt=n=>n.toLocaleString('en-US');
const demoURL=new URL('demo/',location.href).href;
let input=null,current=null,results=[],sourceID=0,configAtRun=null,job=null,saving=false,loading=false;
let materials=[],palette={},catalog,viewer;
let mode='1:4',costs={},excluded=new Set(),advanced={threads:0,cost_weight:0,distances:[1,4,10]};
const preferenceKey='mapweave.studio.preferences.v1';
let preview={};
let notification;
function notify(message,saved=false){
    clearTimeout(notification);
    $('toast').hidden=false;
    $('toast').querySelector('span').textContent=message;
    $('reveal').hidden=!saved;
    notification=setTimeout(()=>$('toast').hidden=true,saved?9500:5400);
}
$('dismiss').onclick=()=>$('toast').hidden=true;
$('reveal').onclick=()=>post({type:'folder'});
function post(message){
    if(!host){notify('请通过 MapWeave-Studio.exe 打开桌面版');return false}
    host.postMessage(message);return true;
}
function chip(m){return '<b class="square" style="background:'+palette[m.base*4+2]+'"></b>'}
const showStock=setupStock(chip,()=>materials);
function config(){
    return {mode,quality:mode==='1:1'?undefined:$('quality').value,
        height:+$('height').value,accuracy:+$('precision').value/100,backend:$('backend').value,
        allow:[],exclude:[...excluded].sort(),costs,split:$('split').checked,...advanced};
}
const defaults=config();
function savePreferences(){
    if(!catalog)return;
    try{
        // 1:1 skips the quality flag in solver requests. Keep it for the next 1:4 run.
        localStorage.setItem(preferenceKey,JSON.stringify({...config(),quality:$('quality').value,preview}));
    }catch{notify('本机设置保存失败，请检查可用存储空间')}
}
function applySettings(c){
    const selection=readMaterials(c);
    if(!['1:1','1:4','both'].includes(c.mode)||!['high','fast'].includes(c.quality)||
        !['cpu','auto','vulkan'].includes(c.backend)||typeof c.split!=='boolean'||
        !Number.isInteger(c.height)||c.height<1||c.height>384||
        !Number.isFinite(c.accuracy)||c.accuracy<0||c.accuracy>1||
        !Number.isInteger(c.threads)||c.threads<0||c.threads>1024||
        !Array.isArray(c.distances)||!c.distances.every(n=>Number.isFinite(n)&&n>0&&n<=100000))
        throw Error('参数无效');
    excluded=selection.excluded;costs=selection.costs;
    advanced={threads:c.threads,cost_weight:selection.weight,distances:c.distances};
    $('height').value=c.height;$('precision').value=Math.round(c.accuracy*100);
    $('height').oninput();$('precision').oninput();
    $('backend').value=c.backend;$('quality').value=c.quality;$('split').checked=c.split;
    setMode(c.mode);syncMats();
}
function setMode(value){
    mode=value;
    document.querySelectorAll('#sampling button').forEach(b=>b.classList.toggle('active',b.dataset.value===mode));
    $('qualityRow').hidden=$('backend').disabled=mode==='1:1';update();
}
function sync(){
    const busy=!!job||saving||loading;
    const dirty=current && JSON.stringify(config())!==configAtRun;
    const hasImage=!!input;
    $('save').disabled=busy||!current;
    $('save').title=dirty?'参数已改动，仍可导出画布上的旧结果':'导出本次结果 · Ctrl+S';
    $('exportWarning').hidden=!dirty;
    $('run').disabled=busy||!hasImage;
    $('open').disabled=busy;
    $('stats').disabled=$('tiles').disabled=busy||!current;
    $('statsExport').disabled=$('save').disabled;
    $('options').inert=busy;$('reset').disabled=busy;
    $('workspace').querySelector('nav').inert=!!job||loading;
    $('viewControls').inert=$('zoomBar').inert=!!job||loading;
    $('versions').inert=busy;
    $('status').classList.toggle('pending',!!dirty||!!job);
    $('status').querySelector('span').textContent=job?'生成中':saving?'正在导出':loading?'读取中':!input?'等待图片':dirty?'参数已更改':!current?'待生成':current.demo?'示例已就绪':'已生成';
}
function update(){
    if(input){
        const {w,h}=input;
        const size=mode==='both'?'两种尺寸':mode==='1:4'?2*w+' × '+2*h+' 格':w+' × '+h+' 格';
        $('dimensions').innerHTML=w+' × '+h+' px '+icon('arrow')+size;
        const wall=k=>{
            const x=Math.ceil(w*k/128),z=Math.ceil(h*k/128);
            return x+' × '+z+'，共 '+fmt(x*z)+' 张';
        };
        const k=mode==='1:1'?1:2;
        const tail=w*k%128 || h*k%128;
        $('tilePlan').textContent=mode==='both'?'1:1　'+wall(1)+'　/　1:4　'+wall(2):
            '地图 '+wall(k)+(tail?'　·　末张 '+(w*k%128||128)+' × '+(h*k%128||128):'');
        $('tilePlan').title='地图墙按列 × 行计算；末张只覆盖画幅，剩余部分保留当地地形';
    }
    sync();
}
function syncMats(){
    const allowed=materials.filter(m=>!excluded.has(m.id));
    const bases=new Set(allowed.map(m=>m.base));
    $('matCount').textContent=allowed.length+' / '+materials.length;
    $('water').checked=!excluded.has('oak_leaves');
    $('swatches').title='当前包含 '+bases.size+' 种基色，点击调整方块和单价';
    const order=[28,15,30,18,19,1,33,31,23,17,32,25,24,16,20,8,22,11,29];
    const colors=[...new Set([...order.filter(i=>bases.has(i)),...bases])];
    $('swatches').innerHTML=colors.slice(0,12).map(id=>'<b style="background:'+palette[id*4+2]+'"></b>').join('')+
        (colors.length>12?'<span>+'+(colors.length-12)+'</span>':'');
    update();
}
for(const name of ['height','precision']){
    const n=$(name),r=$(name+'Range');
    function paint(fromSlider=false){
        if(name==='height' && !fromSlider){
            r.max=+n.value>128?384:128;
            $('highEnd').textContent=r.max+' 层';
        }
        r.value=n.value;
        r.style.setProperty('--progress',(100*(+r.value-r.min)/(r.max-r.min))+'%');
        update();
    }
    n.oninput=e=>{
        paint();
        if(e&&n.value!==''&&n.validity.valid)savePreferences();
    };
    n.onchange=()=>{n.value=Math.round(Math.max(+n.min,Math.min(+n.max,+n.value)));paint();savePreferences()};
    r.oninput=()=>{n.value=r.value;paint(true);savePreferences()};
    paint();
}
document.querySelectorAll('#sampling button').forEach(b=>b.onclick=()=>{setMode(b.dataset.value);savePreferences()});
$('water').onchange=()=>{
    if($('water').checked)excluded.delete('oak_leaves');
    else if(excluded.size===materials.length-1){
        $('water').checked=true;notify('请先选择至少一种其他材料');return;
    }else excluded.add('oak_leaves');
    syncMats();savePreferences();
};
$('split').onchange=$('backend').onchange=$('quality').onchange=()=>{update();savePreferences()};
$('reset').onclick=()=>{
    applySettings(defaults);notify('已恢复默认生成参数');savePreferences();
};

// Stage progress is driven by the native solver, not a timer estimate.
function progress(line){
    if(!job)return;
    const pass=/^cdbs pass (\d+)\/(\d+)/i.exec(line);
    if(pass){
        $('activity').textContent='CDBS 空间优化　'+pass[1]+' / '+pass[2]+' 轮';
        return;
    }
    const m=/^studio (1:1|1:4) (\w+)$/.exec(line);
    if(!m)return;
    const refine=job.config.quality==='high'&&job.config.mode!=='1:1';
    const phases={palette:'预计算混色色盘',solve:'求解颜色与高度',
        ...(refine&&m[1]==='1:4'?{refine:'CDBS 空间优化'}:{}),
        audit:'校验地图颜色',export:'写入投影和材料表',preview:'制作预览'};
    const n=Object.keys(phases).indexOf(m[2]);
    if(n<0)return;
    const offset=job.config.mode==='both' && m[1]==='1:4'?5:0;
    const stages=(job.config.mode==='both'?10:5)+(refine?1:0);
    $('activity').textContent=phases[m[2]];
    $('detail').textContent=m[1]+'　阶段 '+(offset+n+1)+' / '+stages;
    document.querySelector('.meter div').style.width=((offset+n+.25)*100/stages)+'%';
}
function finish(){
    if(job)clearInterval(job.timer);
    job=null;saving=false;$('pending').hidden=true;sync();
}
function start(){
    if($('run').disabled)return;
    if(excluded.size===materials.length){notify('请至少选择一种可用材料');return}
    $('height').onchange();$('precision').onchange();
    const c=config();
    if(!post({type:'run',config:c,demo:input.demo}))return;
    $('toast').hidden=true;
    const start=performance.now();
    job={config:c,timer:setInterval(()=>$('elapsed').textContent=((performance.now()-start)/1000).toFixed(1)+' s',100)};
    $('activity').textContent='正在读取图片';$('elapsed').textContent='0.0 s';
    $('detail').textContent='初始化本地引擎';document.querySelector('.meter div').style.width='2%';
    $('pending').hidden=false;$('cancel').disabled=false;sync();
}
$('run').onclick=start;
$('cancel').onclick=()=>{$('cancel').disabled=true;post({type:'cancel'})};

async function loadResult(url,demo){
    const fetchFile=async name=>{const r=await fetch(url+name);if(!r.ok)throw Error('读取结果失败，请重新生成');return r};
    const [report,csv]=await Promise.all([fetchFile('report.json').then(r=>r.json()),fetchFile('materials.csv').then(r=>r.text())]);
    const validSize=(v,n)=>Array.isArray(v)&&v.length===n&&v.every(x=>Number.isSafeInteger(x)&&x>0);
    if(!['1:1','1:4'].includes(report.mode)||!validSize(report.original,2)||!validSize(report.map_pixels,2)||
       !validSize(report.map_tiles,2)||!validSize(report.schematic_xyz,3)||!Array.isArray(report.settings?.distances))
        throw Error('预览规格不完整，请重新生成');
    const counts=csv.trim().split(/\r?\n/).slice(1).map(row=>{
        const [id,n]=row.split(',');
        const m=catalog.get(id.replace(/^minecraft:/,''));
        if(!m||!Number.isSafeInteger(+n)||+n<=0)throw Error('材料统计无效，请检查材料清单和程序版本');
        return {m,n:Number(n)};
    }).sort((a,b)=>b.n-a.n);
    if(!counts.length)throw Error('材料统计为空，请重新生成');
    return {url,report,demo,counts,total:counts.reduce((sum,c)=>sum+c.n,0)};
}
function display(data,keep=false){
    current=data;
    const r=current?.report;
    $('engine').innerHTML=icon('chip')+(r?r.backend==='vulkan'?'Vulkan':'CPU':'本地计算');
    $('size').innerHTML=icon('size')+(r?r.map_pixels.join(' × ')+' 格':input.w+' × '+input.h+' px');
    $('tiles').hidden=$('stats').hidden=$('levels').hidden=!r;
    if(r){
        $('tiles').innerHTML=icon('tiles')+r.map_tiles.join(' × ')+' 张地图';
        $('levels').innerHTML=icon('layers')+r.schematic_xyz[1]+' 层';
        $('stats').innerHTML=icon('blocks')+fmt(current.total)+' 方块 · 备货 '+icon('next');
        $('stats').title='查看材料统计 · '+r.schematic_xyz[1]+' 层';
    }
    $('versions').hidden=results.length!==2;
    $('versions').querySelectorAll('button').forEach(b=>b.classList.toggle('active',b.dataset.mode===r?.mode));
    viewer.load(input,current,keep,results);
    update();
}
$('versions').querySelectorAll('button').forEach(b=>b.onclick=()=>{
    const target=results.find(x=>x.report.mode===b.dataset.mode);
    if(target&&target!==current)display(target,true);
});
function setSource(info){
    input=info;
    $('name').textContent=info.name;$('name').title=info.name;
    $('example').hidden=!info.demo;
}
async function receive(m){
    switch(m.type){
        case 'input':{
            const tag=++sourceID;
            await ready;
            if(tag!==sourceID)return;
            loading=true;
            results=[];current=null;input=null;sync();
            viewer.clear('正在读取图片…');
            $('name').textContent=$('name').title=m.name;
            $('example').hidden=$('tiles').hidden=$('stats').hidden=$('levels').hidden=$('versions').hidden=true;
            $('size').textContent=$('dimensions').textContent=$('tilePlan').textContent='';
            $('engine').innerHTML=icon('chip')+'本地计算';
            const img=$('preview');
            img.src=m.url;
            try{await img.decode()}catch{
                if(tag!==sourceID)return;
                loading=false;
                viewer.clear('图片解码失败，请重新打开 PNG、JPEG、WebP 或 BMP 图片');
                sync();
                return;
            }
            if(tag!==sourceID)return;
            loading=false;
            setSource({name:m.name,url:m.url,demo:false,w:img.naturalWidth,h:img.naturalHeight});
            $('toast').hidden=true;
            display(null);break;
        }
        case 'progress':progress(m.stage);break;
        case 'done':{
            if(!job)return;
            const c=job.config;
            $('cancel').disabled=true;
            // A completed native job replaces the previous temporary files.
            // Do not leave an old preview/export button pointing to new bytes.
            results=[];current=null;
            try{
                results=await Promise.all((c.mode==='both'?['1x1/','1x4/']:['']).map(dir=>loadResult(m.url+dir,false)));
            }catch(error){display(null);throw error}
            [input.w,input.h]=results[0].report.original;
            configAtRun=JSON.stringify(c);display(results.at(-1));finish();
            notify('已生成 '+results.map(v=>v.report.mode).join(' 和 ')+' 地图画，关闭窗口前请导出');break;
        }
        case 'materialsImported':if($('listDlg').open)importMaterials(m.text);break;
        case 'materialsSaved':materialMessage('已导出 '+m.name);break;
        case 'error':
            if($('listDlg').open)materialMessage(m.message,true);
            else{finish();notify(m.message)}
            break;
        case 'cancelled':finish();notify('已取消生成');break;
        case 'dismissed':finish();break;
        case 'saved':finish();notify('已保存至 '+m.path,true);break;
    }
}
host?.addEventListener('message',e=>receive(e.data).catch(err=>{finish();notify(err.message)}));
$('open').onclick=()=>post({type:'open'});
document.ondragover=e=>{e.preventDefault();if(!job&&!saving&&!loading&&!document.querySelector('dialog[open]'))$('dropMask').hidden=false};
document.ondragleave=e=>{if(!e.relatedTarget)$('dropMask').hidden=true};
document.ondrop=e=>{
    e.preventDefault();$('dropMask').hidden=true;
    const file=e.dataTransfer.files[0];
    if(!file||job||saving||loading||document.querySelector('dialog[open]'))return;
    try{host.postMessageWithAdditionalObjects({type:'drop'},[file])}
    catch{notify('请使用「打开图片」选择本机文件')}
};

// Material changes, including imports, are transactional until applied.
let draft,prices,draftWeight;
function readMaterials(data){
    if(!data||(!Array.isArray(data.allow)&&!Array.isArray(data.exclude)))
        throw Error('缺少材料列表 allow 或 exclude');
    const {allow=[],exclude=[],costs={},cost_weight=advanced.cost_weight}=data;
    if(!Array.isArray(allow)||!Array.isArray(exclude)||(!allow.length&&data.exclude===undefined))
        throw Error('请提供有效的材料列表');
    function materialId(value){
        const id=typeof value==='string'?value.replace(/^minecraft:/,''):'';
        if(!catalog.has(id))throw Error('无法识别的方块 ID '+String(value).slice(0,60));
        return id;
    }
    const allowed=new Set(allow.map(materialId)),excluded=new Set(exclude.map(materialId));
    if(allowed.size)for(const m of materials)if(!allowed.has(m.id))excluded.add(m.id);
    if(excluded.size===materials.length)throw Error('请至少保留一种可用材料');
    if(!costs||typeof costs!=='object'||Array.isArray(costs))throw Error('单价表格式无效');
    const valid=n=>Number.isFinite(n)&&n>=0&&n<=1e9;
    if(!valid(cost_weight))throw Error('材料成本权重超出范围');
    const values={};
    for(const [key,price] of Object.entries(costs)){
        const id=materialId(key);
        if(!valid(price))throw Error(catalog.get(id).name+'的单价无效');
        if(price!==1)values[id]=price;
    }
    return {excluded,costs:values,weight:cost_weight};
}
function materialMessage(message,error=false){
    $('materialMessage').classList.toggle('formError',error);
    $('materialMessage').textContent=message;
}
const priceText=n=>n.toLocaleString('en-US',{maximumSignificantDigits:17});
function picked(){
    const selected=materials.filter(m=>!draft.has(m.id)).map(m=>prices[m.id]??1);
    const bad=document.querySelector('#materialList :invalid');
    const min=Math.min(...selected),max=Math.max(...selected);
    const range=!selected.length||bad?'':(' · 已选单价 '+priceText(min)+(min===max?'':' – '+priceText(max)));
    $('picked').textContent='已选 '+selected.length+' 种材料'+range;
    $('useMats').disabled=$('exportMaterials').disabled=!selected.length||!!bad;
    materialMessage(bad?bad.getAttribute('aria-label')+' 无效':selected.length?'':'请至少选择一种材料',true);
}
function filterRows(){
    const matches=materialMatcher(materials,$('search').value),type=$('filter').value;
    let matched=0;
    for(const row of $('materialList').children){
        const id=row.dataset.id;
        const group=id.split('_').at(-1);
        const category=['wool','concrete','terracotta'].includes(group)?group:'other';
        row.hidden=!!((type&&type!==category)||!matches(catalog.get(id)));
        if(!row.hidden)matched++;
    }
    $('matches').textContent='当前 '+matched+' 种 · 批量操作只影响筛选结果';
    $('all').disabled=$('none').disabled=!matched;
    $('materialList').scrollTop=0;
    updatePriceButton();
}
function updatePriceButton(){
    const field=$('bulkPrice');
    $('setPrice').disabled=$('all').disabled||field.value===''||!field.validity.valid;
}
$('bulkPrice').oninput=updatePriceButton;
$('setPrice').onclick=()=>{
    const price=+$('bulkPrice').value;
    let changed=0;
    for(const row of $('materialList').children)if(!row.hidden){
        row.querySelector('input[type=number]').value=price;
        if(price===1)delete prices[row.dataset.id];else prices[row.dataset.id]=price;
        changed++;
    }
    picked();
    if(!$('useMats').disabled)materialMessage('已调整 '+changed+' 种材料的单价，点击「应用材料」保存。');
};
function renderMaterials(){
    $('filter').value='';$('search').value='';$('bulkPrice').value='';
    $('materialList').innerHTML=materials.map(m=>'<div class="material" data-id="'+m.id+'"><label><input type="checkbox" '+(draft.has(m.id)?'':'checked')+'>'+chip(m)+'<span>'+m.name+'<small>'+m.id+'</small></span></label><input aria-label="'+m.name+' 单价" type="number" step="any" min="0" max="1000000000" required value="'+(prices[m.id]??1)+'"></div>').join('');
    picked();filterRows();
}
function materialDialog(){
    draft=new Set(excluded);prices={...costs};draftWeight=advanced.cost_weight;
    renderMaterials();$('listDlg').showModal();
}
function importMaterials(text){
    try{
        const data=readMaterials(JSON.parse(text));
        draft=data.excluded;prices=data.costs;draftWeight=data.weight;
        renderMaterials();
        materialMessage('已读取配置，成本权重 '+priceText(draftWeight)+'。点击「应用材料」保存。');
    }catch(e){
        materialMessage('导入失败，'+(e instanceof SyntaxError?'请检查 JSON 格式':e.message),true);
    }
}
$('importMaterials').onclick=()=>post({type:'importMaterials'});
$('exportMaterials').onclick=()=>{
    const allow=materials.filter(m=>!draft.has(m.id)).map(m=>m.id);
    post({type:'exportMaterials',text:JSON.stringify({allow,costs:prices,cost_weight:draftWeight},null,2)});
};
$('materials').onclick=$('swatches').onclick=materialDialog;
$('search').oninput=$('filter').onchange=filterRows;
$('materialList').oninput=e=>{
    const row=e.target.closest('.material'),id=row.dataset.id;
    if(e.target.type==='checkbox'){if(e.target.checked)draft.delete(id);else draft.add(id)}
    else if(+e.target.value===1) delete prices[id];else prices[id]=+e.target.value;
    picked();
};
for(const id of ['all','none'])$(id).onclick=()=>{
    for(const row of $('materialList').children)if(!row.hidden){
        row.querySelector('input').checked=id==='all';
        if(id==='all')draft.delete(row.dataset.id);else draft.add(row.dataset.id);
    }
    picked();
};
$('useMats').onclick=()=>{
    excluded=draft;costs=prices;advanced.cost_weight=draftWeight;
    $('listDlg').close();syncMats();savePreferences();
};
$('advanced').onclick=()=>{
    $('threads').value=advanced.threads;$('costWeight').value=advanced.cost_weight;
    $('distances').value=advanced.distances.join(', ');
    document.querySelector('#advancedDlg .formError').textContent='';$('advancedDlg').showModal();
};
$('settingsForm').onsubmit=e=>{
    e.preventDefault();
    const d=$('distances').value.trim();
    const distances=d?[...new Set(d.split(/[，,\s]+/).map(Number))]:[];
    if(distances.some(n=>!(n>0&&n<=100000))){document.querySelector('#advancedDlg .formError').textContent='距离应大于 0 且不超过 100000 格';return}
    advanced={threads:+$('threads').value,cost_weight:+$('costWeight').value,distances};
    $('advancedDlg').close();update();savePreferences();
};
$('save').onclick=()=>{
    const r=current.report;
    $('exportBody').querySelector('.summary').textContent=input.name+'　·　'+r.mode+'　·　'+r.schematic_xyz.join(' × ')+' 方块';
    $('packageDesc').textContent=(results.length===2?'两种模式的':'')+'完整投影、识别模板、'+(r.settings.split?'分材料投影、':'')+'用料表、分图统计与预览';
    $('fullDesc').textContent=r.mode+'　·　同名的 .litematic 和 .mwtemplate 文件';
    $('exportDlg').showModal();
};
for(const b of document.querySelectorAll('[data-kind]'))b.onclick=()=>{
    $('exportDlg').close();
    saving=post({type:'export',kind:b.dataset.kind,mode:current.report.mode,demo:current.demo});sync();
};
$('stats').onclick=()=>showStock(current);
$('statsExport').onclick=()=>{$('statsDlg').close();$('save').click()};
$('help').onclick=()=>$('helpDlg').showModal();
for(const b of document.querySelectorAll('.close'))b.onclick=()=>b.closest('dialog').close();
for(const dlg of document.querySelectorAll('dialog'))dlg.onclick=e=>{
    if(e.target!==dlg)return;
    const r=dlg.getBoundingClientRect();
    if(e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom)dlg.close();
};
document.addEventListener('keydown',e=>{
    if(document.querySelector('dialog[open]')||job||saving||loading)return;
    const key=e.key.toLowerCase();
    if(e.ctrlKey&&['o','s','enter'].includes(key)){e.preventDefault();$(({o:'open',s:'save',enter:'run'})[key]).click();return}
    if(e.ctrlKey||e.metaKey||e.altKey||e.isComposing||e.target.matches('input,select,textarea'))return;
    if(key==='f1')$('help').click();
    if(key==='0')viewer?.reset();
    if(key==='1')viewer?.actual();
    if(key==='['||key===']')viewer?.jump(key===']'?1:-1);
    if(key==='g'&&!e.repeat)$('grid').click();
    if(key==='c'&&!e.repeat)$('compare').click();
    if(key==='t'&&!e.repeat&&!$('topView').hidden)$('topView').click();
    if(key==='f'||(key==='escape'&&document.body.classList.contains('focus')))$('focus').click();
});
const ready=(async()=>{
    const res=await fetch('catalog.json');
    ({materials,palette}=await res.json());catalog=new Map(materials.map(m=>[m.id,m]));
    try{
        const saved=JSON.parse(localStorage.getItem(preferenceKey));
        if(saved){
            applySettings(saved);
            if(saved.preview&&typeof saved.preview==='object')preview=saved.preview;
        }else syncMats();
    }catch{syncMats();notify('无法读取上次的设置，已使用默认参数')}
    viewer=setupViewer(palette,notify,preview,savePreferences);
})();
ready.then(async()=>{
    if(sourceID)return;
    const demo=await loadResult(demoURL,true);
    if(sourceID)return;
    const [w,h]=demo.report.original;
    setSource({w,h,demo:true,name:'富士暮色.png',url:demoURL+'original.png'});
    // The bundled demo was generated with defaults, regardless of restored preferences.
    results=[demo];configAtRun=JSON.stringify(defaults);display(demo);
}).catch(e=>notify('界面载入失败，请检查解压目录。'+e.message));
