'use strict';
'require view';
'require rpc';
const listDevices=rpc.declare({object:'wrtsense',method:'list',reject:true});
const saveDevice=rpc.declare({object:'wrtsense',method:'set',params:['zone','mac','name','icon'],reject:true});
const prefKey='wrtsense.language';
function preference(){try{return localStorage.getItem(prefKey)}catch{return null}}
function makeNetwork(snapshot, preferenceValue=preference(), search='', initialFilter=0){
 const mode=['ru','en'].includes(preferenceValue)?preferenceValue:'auto';
 const automatic=/^ru(?:[-_]|$)/i.test(document.documentElement.lang || globalThis.L?.env?.lang || '')?'ru':'en';
 const language=mode==='auto'?automatic:mode;
 const tr=(en,ru)=>language==='ru'?ru:en;
 const host=document.createElement('div');host.className='wrthome-network';
 const root=host.attachShadow({mode:'open'});
 host.lang=language;
 root.innerHTML=`<style>
*{box-sizing:border-box}:host{margin:0;background:#f3f6fa;color:#17283b;font:16px system-ui,sans-serif;--muted:#586a7e;--accent:#00665a}main{max-width:880px;margin:auto;padding:20px clamp(12px,4vw,36px) 36px}header,.line,.row,.search,nav,.actions{display:flex;align-items:center;gap:12px}header,.line{justify-content:space-between}header{font-weight:650;font-size:14px}header span{color:var(--muted);font-size:12px;letter-spacing:1px}svg{width:22px;height:22px;flex-shrink:0;fill:none;stroke:currentColor;stroke-width:1.75;stroke-linecap:round;stroke-linejoin:round}header svg{background:#006b5d;color:white;padding:6px;border-radius:10px;width:34px;height:34px}h1{font-size:31px;letter-spacing:-1px;margin:21px 0 16px}button,input{color:inherit;font:inherit;border:0;background:none}button{cursor:pointer;min-height:44px;border-radius:11px}button:active{transform:scale(.985)}button:focus-visible,input:focus-visible{outline:2px solid #00947c;outline-offset:1px}.search,section,dialog{background:white;border:1px solid #dee5ec;border-radius:17px}.search{padding:0 13px;color:var(--muted);border-radius:13px;gap:8px}input{width:100%;min-width:0;height:46px;color:#17283b}input::placeholder{color:#647487}nav{gap:4px;margin:12px 0 15px}nav button{font-size:14px;padding:0 12px;color:var(--muted);font-weight:600}button[aria-pressed=true]{background:#dbf1eb;color:var(--accent)}nav button[aria-pressed=true],.primary{background:#006b5d;color:white}section{overflow:hidden;box-shadow:0 4px 14px #14355104}.row{width:100%;text-align:left;padding:14px;border-radius:0}.row+.row{border-top:1px solid #edf0f4}.row:hover{background:#f9fbfc}.tile{display:grid;place-items:center;position:relative;flex:none;width:46px;height:46px;border-radius:14px;background:var(--bg);color:var(--ink)}.tile svg{width:27px;height:27px}.tile:after{content:'';position:absolute;bottom:-1px;right:-1px;width:9px;height:9px;border-radius:60%;border:2px solid white;background:#099c70}.past .tile{color:#637389;background:#eef1f5}.past .tile:after{background:#9daab9}.info{min-width:0;flex:1}.info b{display:block;font-weight:625;overflow-wrap:anywhere;letter-spacing:-.3px}.info small{display:block;margin-top:4px;color:var(--muted);font-size:13px;font-variant-numeric:tabular-nums}.row>svg{color:#8090a1;width:17px}.empty,footer{text-align:center;color:var(--muted);padding:22px;font-size:14px}footer{font-size:12px}dialog{border:none;width:min(440px,96%);color:inherit;padding:20px;max-height:94dvh}dialog::backdrop{background:#11273d66}h2{font-size:20px;margin:0}#close{width:44px;display:grid;place-items:center}label,p{display:block;font-size:14px;color:var(--muted);margin:12px 0 6px}#name{background:#f3f6fa;padding:0 10px;border-radius:10px}#picker{display:grid;grid-template-columns:repeat(5,1fr);gap:5px}#picker button{padding:0;border:1px solid #dfe7ed;display:grid;place-items:center}#picker button[aria-pressed=true]{border-color:#008776}.actions{margin-top:16px}.actions button{flex:1;font-size:14px;font-weight:600}.actions button:first-child{color:var(--accent)}#notice{font-size:13px;color:var(--accent)}@media(max-width:365px){nav button{font-size:13px;padding:0 7px}.row{padding:12px 9px;gap:9px}.info small{font-size:12px}}@media(min-width:660px){.info{display:flex;align-items:center;justify-content:space-between;gap:12px}.info small{margin:0;font-size:14px;white-space:nowrap}.row{gap:18px;padding:13px 22px}.search{width:310px}.tools{display:flex;align-items:center;justify-content:space-between;flex-direction:row-reverse;margin-bottom:16px}nav{margin:0}}

:host{display:block;min-width:0;background:transparent;font:inherit;font-size:16px;line-height:1.4;--ink-main:var(--proton-fg,#17283b);--paper:var(--proton-card-solid,#fff);--line:var(--proton-border,#dee5ec);--muted:var(--proton-fg-secondary,#526478);--accent:var(--proton-accent,#006b5d);color:var(--ink-main)}
main{max-width:980px;padding:12px 0 24px}header{display:none}h1{margin-top:0;font-size:28px}.row,button,input,dialog{font-family:inherit;color:var(--ink-main)}.search,section,dialog{background:var(--paper);border-color:var(--line);box-shadow:var(--proton-shadow,0 4px 12px #11223309)}
.row+.row{border-color:var(--line)}.row:hover,#name{background:var(--proton-bg-hover,#eef4fa)}.row>svg{color:var(--muted)}.tile{background:color-mix(in srgb,var(--ink) 13%,var(--paper));color:color-mix(in srgb,var(--ink) 56%,var(--ink-main))}.tile:after{border-color:var(--paper);background:var(--proton-success,#099c70)}.past .tile{background:var(--proton-bg-hover,#eef1f5);color:var(--muted)}.past .tile:after{background:var(--muted)}
input::placeholder{color:var(--proton-muted,#647487)}button:focus-visible,input:focus-visible{outline-color:var(--accent)}#picker button{border-color:var(--line)}#picker button[aria-pressed=true]{border-color:var(--accent);background:color-mix(in srgb,var(--accent) 15%,var(--paper));color:var(--ink-main)}
nav{flex-wrap:wrap}nav button[aria-pressed=true],.primary{background:var(--accent);color:var(--on-accent,#fff)}.actions button:first-child{color:var(--ink-main)}dialog{max-width:95vw;max-height:92vh;max-height:92dvh}footer{padding:18px 0}#meta{overflow-wrap:anywhere}button{line-height:1.25}#picker button{min-width:0}.info small{line-height:1.45}
@media(max-width:760px){.tools{display:block}.search{width:100%}nav{margin:12px 0}.info{display:block}.info small{white-space:normal;margin-top:4px}}
.ws-heading{display:flex;align-items:center;justify-content:space-between;gap:8px;flex-wrap:wrap;margin:8px 0 16px}.ws-heading h1{margin:0}.ws-heading select{font:inherit;font-size:14px;max-width:48%;min-height:40px;padding:4px 8px;border:1px solid currentColor;border-radius:10px;background:inherit;color:inherit}.ws-heading option{background:Canvas;color:CanvasText}
:host([data-ws-scheme=dark]){color-scheme:dark;--ink-main:var(--proton-fg,#f3f6fa);--paper:var(--proton-card-solid,#303338);--line:var(--proton-border,#51565e);--muted:var(--proton-fg-secondary,#c4cfdb);--accent:var(--proton-accent,#65debf);--ws-hover:var(--proton-bg-hover,#3d424a)}
:host([data-ws-scheme=light]){color-scheme:light}
.ws-heading select{background:var(--paper);color:var(--ink-main);border-color:var(--line);min-height:44px}
select:focus-visible{outline:2px solid var(--accent)}
.row:hover,#name,.past .tile{background:var(--ws-hover,var(--proton-bg-hover,#eef4fa))}
input::placeholder{color:var(--muted);opacity:1}
.ws-radio{display:inline-flex;align-items:center;gap:5px;white-space:nowrap;vertical-align:baseline}
.ws-radio .ws-signal{width:17px;height:13px;color:var(--ink-main);stroke-width:2}
.ws-signal path:not([data-lit]){opacity:.27}
:host([data-ws-scheme=dark]) .row:not(.past) .tile{background:color-mix(in srgb,var(--ink) 28%,var(--paper));color:color-mix(in srgb,var(--ink) 24%,white)}
@media(max-width:760px){main{padding-inline:8px}.info small{font-size:14px}nav button{padding-inline:8px}}
#traffic{margin:12px 0 0;padding:10px 12px;border:1px solid var(--line);border-radius:12px;background:color-mix(in srgb,var(--ink-main) 5%,var(--paper))}
#traffic h3{margin:0 0 8px;font-size:14px;font-weight:600;color:var(--muted)}
#traffic dl{display:grid;grid-template-columns:auto 1fr;gap:2px 12px;margin:0}
#traffic dt{font-size:14px;color:var(--muted)}
#traffic dd{margin:0;text-align:right;font-size:14px;font-variant-numeric:tabular-nums;overflow-wrap:anywhere}
#traffic small{display:block;margin-top:6px;font-size:13px;line-height:1.4;color:var(--muted)}
#traffic [hidden]{display:none}
</style><main><header><div class="line"><svg viewBox="0 0 24 24"><path d="M3 11 12 3l9 8v9H3zM8 13q4-3 8 0m-6 2q2-1.6 4 0M12 17h.1"/></svg>OpenWrt</div><span>WrtSense</span></header><div class="ws-heading"><h1>${tr('My Network','Моя сеть')}</h1><select id="ws-language" aria-label="${tr('WrtSense language','Язык WrtSense')}"><option value="auto">${tr('Follow LuCI','Как в LuCI')}</option><option value="en">English</option><option value="ru">Русский</option></select></div><div class="tools"><label class="search" style="margin:0"><svg viewBox="0 0 24 24"><circle cx="10" cy="10" r="7"/><path d="m15 15 6 6"/></svg><input type="search" id="search" placeholder="${tr('Search by name or IP','Поиск по имени или IP')}" aria-label="${tr('Search by name or IP','Поиск по имени или IP')}"></label><nav aria-label="${tr('Status','Статус')}"></nav></div><section aria-label="${tr('Devices','Устройства')}"></section><footer>WrtSense</footer></main>
<dialog aria-labelledby="heading"><form><div class="line"><h2 id="heading">${tr('Device','Устройство')}</h2><button type="button" id="close" aria-label="${tr('Close','Закрыть')}"><svg viewBox="0 0 24 24"><path d="m6 6 12 12M6 18 18 6"/></svg></button></div><small id="meta"></small><div id="traffic" role="group" aria-labelledby="traffic-heading" hidden><h3 id="traffic-heading">${tr('Wi‑Fi traffic','Трафик Wi‑Fi')}</h3><dl id="traffic-rows"><dt>${tr('Download','Скачивание')}</dt><dd id="traffic-down"></dd><dt>${tr('Upload','Отдача')}</dt><dd id="traffic-up"></dd></dl><small id="traffic-empty" hidden></small><small id="traffic-interval" hidden></small></div><label for="name">${tr('Name','Название')}</label><input id="name" maxlength="48" required pattern=".*\\S.*"><p id="chosen"></p><div id="picker"></div><p id="original"></p><div class="actions"><button type="button" id="reset">${tr('Reset to auto','Вернуть авто')}</button><button class="primary">${tr('Save','Сохранить')}</button></div></form></dialog>
`;

const $=s=>root.querySelector(s),icons=[[tr('Phone','Телефон'),'M8 2h8q2 0 2 2v16q0 2-2 2H8q-2 0-2-2V4q0-2 2-2ZM10 5h4m-3 14h2'],[tr('Tablet','Планшет'),'M4 3h16v18H4zM11 18h2'],[tr('Laptop','Ноутбук'),'M4 16V5h16v11M2 16h20l-2 3H4z'],[tr('Computer','Компьютер'),'M2 4h20v13H2zM12 17v4m-4 0h8M2 14h20'],[tr('TV','Телевизор'),'M2 4h20v14H2zM8 18l-3 3m11-3 3 3'],[tr('TV box','ТВ-приставка'),'M2 10h14v9H2zM5 15h1M19 3h3v15h-3zM20.5 6v1'],[tr('Game console','Консоль'),'M7 6h10q4 0 5 12-1 4-6-2H8q-5 6-6 2Q3 6 7 6ZM6 11h4m-2-2v4m7-1h.1m2-2h.1'],[tr('Watch','Часы'),'M8 6V2h8v4M8 18v4h8v-4M6 6h12v12H6zM12 9v3l2 1'],[tr('Printer','Принтер'),'M6 8V3h12v5M6 17H2V8h20v9h-4M6 14h12v7H6zM17 11h1'],[tr('Camera','Камера'),'M3 6h13v12H3zM16 10l6-3v10l-6-3'],[tr('Router','Роутер'),'M2 13h20v7H2zM5 13V4m14 9V4M6 16h1m3 0h1M9 7q3-3 6 0m-4 2h2'],[tr('IoT · Smart home','IoT · Умный дом'),'M2 11l10-8 10 8M5 10v11h14V10M12 11v4m-3 2 3-2 3 2M12 10h.01M8 18h.01m8 0h.01'],[tr('Unknown','Неизвестное'),'M5 5h14v14H5zM10 10a2 2 0 1 1 3 2l-1 1m0 3h.1']];
const palette=[['#e1f3eb','#08725c'],['#e7eefe','#365eb5'],['#efe9fc','#7149ad'],['#fff1dc','#a95610'],['#fae7ed','#a2365a']];
const ids=['phone','tablet','laptop','computer','tv','box','console','watch','printer','camera','router','iot','unknown'];
const band=f=>f>=2400&&f<=2500?tr('2.4 GHz','2,4 ГГц'):f>=4900&&f<5925?tr('5 GHz','5 ГГц'):f>=5925&&f<=7125?tr('6 GHz','6 ГГц'):'';
const signalLabel=dbm=>dbm===null?'':tr('Signal: ','Сигнал: ')+dbm+' dBm';
const counter=v=>Number.isSafeInteger(v)&&v>=0;
function trafficOf(x){
 if(!(x.wifi&&x.present))return null;
 const down=x.download_bps,up=x.upload_bps,interval=x.traffic_interval_seconds;
 if(!counter(down)||!counter(up)||!Number.isSafeInteger(interval)||interval<1||interval>30)return null;
 return {down,up,interval};
}
function rate(bps){
 let value=bps/1e3,unit=tr('kb/s','кбит/с');
 if(Math.round(value*10)/10>=1000){value=bps/1e6;unit=tr('Mb/s','Мбит/с')}
 const digits=value<10?2:value<100?1:0;
 return new Intl.NumberFormat(language,{maximumFractionDigits:digits}).format(value)+' '+unit;
}
function indicator(dbm){
 if(dbm===null)return '';
 const level=dbm>=-55?4:dbm>=-67?3:dbm>=-78?2:1;
 return `<svg class="ws-signal" viewBox="0 0 17 13" aria-hidden="true">${[3,5,8,11].map((h,i)=>`<path ${i<level?'data-lit':''} d="M${2+4*i} 12v-${h-1}"/>`).join('')}</svg>`;
}
function parse(result){
 if(!Array.isArray(result?.devices))throw Error(tr('No WrtSense data','Нет данных WrtSense'));
 return result.devices.map(x=>{
  const spectrum=x.wifi&&x.present&&Number.isInteger(x.frequency_mhz)?band(x.frequency_mhz):'';
  const dbm=x.wifi&&x.present&&Number.isInteger(x.signal_dbm)&&x.signal_dbm>=-127&&x.signal_dbm<0?x.signal_dbm:null;
  return {...x,title:x.name||tr('Unknown device','Неизвестное устройство'),id:ids.includes(x.icon)?ids.indexOf(x.icon):12,icon:undefined,online:x.present,dbm,traffic:trafficOf(x),link:x.wifi?['Wi-Fi',spectrum].filter(Boolean).join(' '):x.present?tr('Online','В сети'):tr('Status unknown','Статус неизвестен')};
 });
}
let data=parse(snapshot);
$('#search').value=search;
const selector=$('#ws-language');selector.value=mode;
selector.onchange=()=>{
 const next=selector.value;
 try{if(next==='auto')localStorage.removeItem(prefKey);else localStorage.setItem(prefKey,next)}catch{}
 const replacement=makeNetwork(snapshot,next,$('#search').value,filter);
 host.replaceWith(replacement);
 replacement.shadowRoot.querySelector('#ws-language').focus();
};
const svg=i=>`<svg aria-hidden="true" viewBox="0 0 24 24"><path d="${icons[i][1]}"/></svg>`;let filter=initialFilter,active,choice;const dialog=$('dialog');
function draw(){
 const list=$('section');list.replaceChildren();const text=$('#search').value.toLowerCase().trim();
 data.forEach((item,i)=>{
  const title=item.alias||item.title,id=item.icon??item.id;
  if((filter===1&&!item.online)||(filter===2&&item.online)||!(title+' '+item.ip).toLowerCase().includes(text))return;
  const b=document.createElement('button');b.className='row'+(item.online?'':' past');
  const [bg,ink]=palette[[0,1,1,1,2,2,4,0,1,2,0,3,1][id]];
  b.innerHTML=`<span class="tile" style="--bg:${bg};--ink:${ink}">${svg(id)}</span><span class="info"><b></b><small><span class="ws-radio">${indicator(item.dbm)}</span></small></span><svg aria-hidden="true" viewBox="0 0 24 24"><path d="m9 6 6 6-6 6"/></svg>`;
  const small=b.querySelector('small'),radio=small.firstElementChild;
  if(item.ip)small.prepend(item.ip+' · ');
  radio.prepend(item.link);
  b.querySelector('b').textContent=title;
  b.setAttribute('aria-label',[title,icons[id][0],item.online?tr('online','в сети'):tr('status unknown','статус неизвестен'),item.ip,item.wifi?item.link:'',signalLabel(item.dbm)].filter(Boolean).join(', '));
  b.onclick=()=>openEdit(i);list.append(b);
 });
 if(!list.childElementCount)list.innerHTML=tr('<div class="empty">No devices found</div>','<div class="empty">Устройств не найдено</div>');
 root.querySelectorAll('nav button').forEach((el,i)=>el.setAttribute('aria-pressed',i===filter));
}
function counts(){
 const on=data.filter(x=>x.online).length;
 [tr('All ','Все ')+data.length,tr('Online ','В сети ')+on,tr('Unknown ','Без статуса ')+(data.length-on)].forEach((label,i)=>{
  let b=$('nav').children[i];if(!b){b=document.createElement('button');b.onclick=()=>{filter=i;draw()};$('nav').append(b)}
  b.textContent=label;
 });
}
counts();
let generation=0;
const banner=document.createElement('p');banner.setAttribute('role','status');banner.hidden=true;$('section').before(banner);
async function refresh(){
 if(!host.isConnected)return;
 if(!document.hidden&&!dialog.open){
  const seq=++generation;
  try{
   const result=await listDevices();const next=parse(result);
   if(seq===generation&&host.isConnected&&!dialog.open){
    snapshot=result;banner.hidden=true;
    if(JSON.stringify(data)!==JSON.stringify(next)){data=next;counts();draw()}
   }
  }catch{if(seq===generation){banner.textContent=tr('Could not refresh the list. Showing previous data.','Не удалось обновить список. Показаны предыдущие данные.');banner.hidden=false}}
 }
 if(host.isConnected)setTimeout(refresh,10000);
}
setTimeout(refresh,10000);
function pick(id){choice=id;$('#chosen').textContent=tr('Icon · ','Иконка · ')+icons[id][0];root.querySelectorAll('#picker button').forEach((el,i)=>el.setAttribute('aria-pressed',i===id))}
icons.forEach(([label],i)=>{let b=document.createElement('button');b.type='button';b.innerHTML=svg(i);b.title=label;b.setAttribute('aria-label',label);b.onclick=()=>pick(i);$('#picker').append(b)});
let iconDirty=false,resetting=false;
$('#picker').addEventListener('click',e=>{if(e.target.closest('button'))iconDirty=true});
function showTraffic(item){
 const box=$('#traffic'),wifi=!!(item.wifi&&item.online),rows=$('#traffic-rows'),interval=$('#traffic-interval'),empty=$('#traffic-empty'),t=item.traffic;
 box.hidden=!wifi;
 if(!wifi)return;
 if(t){
  $('#traffic-down').textContent=rate(t.down);
  $('#traffic-up').textContent=rate(t.up);
  interval.textContent=tr('average over '+t.interval+' s','среднее за '+t.interval+' с');
  rows.hidden=interval.hidden=false;empty.hidden=true;empty.textContent='';
 }else{
  $('#traffic-down').textContent=$('#traffic-up').textContent='';
  rows.hidden=interval.hidden=true;
  empty.textContent=tr('No data','Нет данных');empty.hidden=false;
 }
}
function openEdit(i){active=data[i];resetting=iconDirty=false;$('#name').value=active.title;$('#meta').textContent=[active.ip,active.link,signalLabel(active.dbm)].filter(Boolean).join(' · ');$('#original').textContent=tr('Name source: ','Источник имени: ')+(active.source==='Владелец'?tr('Owner','Владелец'):active.source==='cache'?tr('Cached DHCP name','Сохранённое имя DHCP'):active.source||tr('unavailable','нет данных'));showTraffic(active);pick(active.id);dialog.showModal()}
$('#close').onclick=()=>dialog.close();
$('#reset').onclick=()=>{resetting=true;iconDirty=false;$('#original').textContent=tr('Save to restore the automatic name and icon.','Сохраните, чтобы вернуть автоматическое имя и иконку.')};
$('form').onsubmit=async e=>{
 e.preventDefault();const button=$('.primary');if(button.disabled)return;
 const name=$('#name').value.trim();const alias=resetting?'':name===active.title?active.alias:name;
 const icon=resetting?'':iconDirty?ids[choice]:active.override;
 if(new TextEncoder().encode(alias).length>128){$('#original').textContent=tr('Name is too long','Слишком длинное имя');return;}
 ++generation;button.disabled=true;const item=active;
 try {
  const saved=await saveDevice(item.zone,item.mac,alias,icon);
  if(!saved?.ok)throw Error();
  const result=await listDevices();const fresh=parse(result);const updated=fresh.find(v=>v.mac===item.mac&&v.zone===item.zone);
  if(!updated||updated.alias!==alias||updated.override!==icon)throw Error();
  snapshot=result;data=fresh;if(active===item)dialog.close();$('#search').value='';counts();draw();
 } catch {$('#original').textContent=tr('Could not verify the change. Refresh the list.','Не удалось подтвердить сохранение. Обновите список.')} finally{button.disabled=false}
};$('#search').oninput=draw;draw();
 const media=matchMedia('(prefers-color-scheme: dark)');
 function contrast(){
 if(!host.isConnected)return;
 let dark=media.matches;
 for(let node=host.parentElement;node;node=node.parentElement){
  const rgba=getComputedStyle(node).backgroundColor.match(/[\d.]+/g)?.map(Number);
  if(!rgba || rgba[3]<0.8)continue;
  dark=rgba[0]*.213+rgba[1]*.715+rgba[2]*.072<125;
  break;
 }
 host.dataset.wsScheme=dark?'dark':'light';
 const swatch=root.querySelector('nav [aria-pressed=true]');
 const rgb=getComputedStyle(swatch).backgroundColor.match(/[0-9.]+/g);
 if(!rgb)return;
 const [r,g,b]=rgb.map(v=>v/255).map(v=>v<=.04045?v/12.92:((v+.055)/1.055)**2.4);
 host.style.setProperty('--on-accent',.2126*r+.7152*g+.0722*b>.179?'#070a10':'#fff');
 }
 const observer=new MutationObserver(()=>{if(!host.isConnected){observer.disconnect();media.removeEventListener('change',contrast);return}contrast()});
 requestAnimationFrame(()=>{if(!host.isConnected)return;media.addEventListener('change',contrast);contrast();observer.observe(document.documentElement,{attributes:true,attributeFilter:['data-theme','data-darkmode','style','class']});observer.observe(host.parentElement,{childList:true})});
 return host;
}
return view.extend({load:()=>listDevices(),render:makeNetwork,handleSave:null,handleSaveApply:null,handleReset:null});
