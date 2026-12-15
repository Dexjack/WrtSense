// Offline Chromium check for localized Wi-Fi traffic in the WrtSense details dialog.
// Synthetic RPC adapter only: no LuCI, no HTTP, no Rust child processes, no backend.
// Optional pinned theme CSS: WS_THEME_CSS=/path/proton.css:/path/bootstrap.css (read-only).
const {chromium}=require('playwright-core'),fs=require('fs'),path=require('path'),assert=require('node:assert/strict');
const viewPath=process.env.WS_VIEW||path.join(__dirname,'..','luci','network.js');
const source=fs.readFileSync(viewPath,'utf8');
// Structural guards: the change stays inside the view and adds no RPC or polling.
const methods=[...source.matchAll(/method:'([^']+)'/g)].map(m=>m[1]).sort();
assert.deepEqual(methods,['list','set'],`expected only the existing wrtsense.list/set declarations, got ${methods}`);
assert.equal((source.match(/rpc\.declare\(/g)||[]).length,2,'no new rpc.declare');
assert.equal((source.match(/setTimeout\(refresh,10000\)/g)||[]).length,2,'polling interval must stay 10000 ms');

const NB='\u2011';// U+2011 non-breaking hyphen used in the localized "Wi-Fi" label
const base={zone:'br-lan',icon:'tv',wifi:true,present:true,source:'DHCP',alias:'',override:'',signal_dbm:-62,frequency_mhz:5180};
const device=o=>({...base,ip:'',name:'',mac:'02:00:00:00:00:'+String(o.n).padStart(2,'0'),...(()=>{const{n,...rest}=o;return rest})()});
let rows=[
 device({n:1,ip:'192.0.2.11',name:'iPhone',download_bps:2500000,upload_bps:125000,traffic_interval_seconds:3}),
 device({n:2,ip:'192.0.2.12',name:'Zero',download_bps:0,upload_bps:0,traffic_interval_seconds:5}),
 device({n:3,ip:'192.0.2.13',name:'Legacy'}),
 device({n:4,ip:'192.0.2.14',name:'Partial',download_bps:1000,traffic_interval_seconds:3}),
 device({n:5,ip:'192.0.2.15',name:'Bad',download_bps:-1,upload_bps:1.5,traffic_interval_seconds:0}),
 device({n:6,ip:'192.0.2.16',name:'Stale',download_bps:1000,upload_bps:1000,traffic_interval_seconds:31}),
 device({n:7,ip:'192.0.2.17',name:'Wired',wifi:false,download_bps:1000,upload_bps:1000,traffic_interval_seconds:3}),
 device({n:8,ip:'192.0.2.18',name:'Offline',present:false,download_bps:1000,upload_bps:1000,traffic_interval_seconds:10}),
 device({n:9,ip:'192.0.2.19',name:'NoSignal',signal_dbm:null,frequency_mhz:null,download_bps:1500,upload_bps:250000,traffic_interval_seconds:7}),
 device({n:10,ip:'192.0.2.20',name:'Texty',download_bps:'1000',upload_bps:'1000',traffic_interval_seconds:'3'}),
];
const calls=[];
const rates=['kb/s','Mb/s','кбит/с','Мбит/с'];
(async()=>{
const browser=await chromium.launch({executablePath:'/usr/bin/chromium',args:['--no-sandbox']});
try{
 const p=await browser.newPage({offline:true,viewport:{width:390,height:840},hasTouch:true,isMobile:true});
 p.setDefaultTimeout(4000);
 const errors=[];p.on('pageerror',e=>errors.push(e.message));
 await p.exposeFunction('invoke',(method,...params)=>{
  calls.push([method,...params]);
  if(method==='list')return {devices:rows.map(r=>({...r}))};
  assert.equal(method,'set',`unexpected RPC method ${method}`);
  const [zone,mac,alias,icon]=params;
  const row=rows.find(r=>r.zone===zone&&r.mac===mac);
  assert.ok(row,`unexpected set target ${zone} ${mac}`);
  row.alias=alias;row.override=icon;
  return {ok:true};
 });
 async function boot(lang){
  await p.reload();
  await p.evaluate(value=>{
   document.documentElement.lang=value;
   const meta=document.createElement('meta');meta.name='viewport';meta.content='width=device-width, initial-scale=1';document.head.append(meta);
  },lang);
  await p.evaluate(async code=>{
    // Same loader as tools/check_view.cjs: the local view file under test is the only
    // code passed here, and it expects LuCI's `view`/`rpc` globals.
    const view=new Function('view','rpc',code)({extend:x=>x},{declare:({method})=>(...args)=>window.invoke(method,...args)});
    document.body.replaceChildren(view.render(await view.load()));
  },source);
 }
 async function tapRow(name){
  const ok=await p.evaluate(n=>{
   const root=document.querySelector('.wrthome-network').shadowRoot;
   const row=[...root.querySelectorAll('.row')].find(r=>(r.getAttribute('aria-label')||'').startsWith(n));
   if(!row)return false;row.click();return true;
  },name);
  assert.ok(ok,`row not found: ${name}`);
  await p.locator('dialog[open]').waitFor();
 }
 const read=()=>p.evaluate(()=>{
  const root=document.querySelector('.wrthome-network').shadowRoot;
  const text=el=>el?el.textContent.trim():null;
  const box=root.querySelector('#traffic');
  const rowsEl=root.querySelector('#traffic-rows');
  return {
   boxPresent:!!box,
   hidden:box?box.hidden:null,
   visible:box?box.getClientRects().length>0:false,
   heading:text(box&&box.querySelector('#traffic-heading')),
   labels:box?[...box.querySelectorAll('dt')].map(t=>t.textContent.trim()):[],
   down:text(root.querySelector('#traffic-down')),
   up:text(root.querySelector('#traffic-up')),
   interval:text(root.querySelector('#traffic-interval')),
   empty:text(root.querySelector('#traffic-empty')),
   emptyShown:root.querySelector('#traffic-empty')?!root.querySelector('#traffic-empty').hidden:false,
   rowsShown:rowsEl?!rowsEl.hidden:false,
   note:text(box&&box.querySelector('#traffic-note')),
   role:box?box.getAttribute('role'):null,
   labelledBy:box?box.getAttribute('aria-labelledby'):null,
   describedBy:box?box.getAttribute('aria-describedby'):null,
   boxText:box?box.innerText:'',
   meta:text(root.querySelector('#meta')),
   nameValue:root.querySelector('#name').value,
   pickerButtons:root.querySelectorAll('#picker button').length,
   dialogText:root.querySelector('dialog').innerText,
   listText:root.querySelector('section').innerText,
   rowLabels:[...root.querySelectorAll('.row')].map(r=>r.getAttribute('aria-label')),
  };
 });
 async function details(name){await tapRow(name);return read()}
 async function close(){await p.locator('#close').click();await p.locator('dialog[open]').waitFor({state:'hidden'})}
 const noRates=(text,where,allowed)=>{for(const unit of rates)if(allowed!==unit)assert.ok(!text.includes(unit),`${where} must not show ${unit}: ${JSON.stringify(text)}`)};

 // ---------- English ----------
 await boot('en');
 assert.equal(await p.locator('h1').innerText(),'My Network');
 let state=await read();
 assert.ok(!state.listText.includes('Traffic'),'main list must stay free of the traffic section');
 for(const unit of rates)assert.ok(!state.listText.includes(unit),`main list must not show ${unit}`);
 assert.ok(!/\bbit\/s\b/.test(state.listText),'main list must not show bit/s');
 state=await read();
 for(const label of state.rowLabels)assert.ok(!/kb\/s|Mb\/s|бит\/с/.test(label),`row aria-label leaked traffic: ${label}`);

 let d=await details('iPhone');
 assert.equal(d.visible,true,'EN: traffic section visible for associated Wi-Fi client');
 assert.equal(d.heading,'Wi'+NB+'Fi traffic','EN heading');
 assert.deepEqual(d.labels,['Download','Upload'],'EN direction labels');
 assert.equal(d.down,'2.5 Mb/s','EN download of 2500000 bps');
 assert.equal(d.up,'125 kb/s','EN upload of 125000 bps');
 assert.equal(d.interval,'average over 3 s','EN interval stated');
 assert.equal(d.emptyShown,false,'EN: no empty marker while data is valid');
 assert.match(d.note,/local network/i,'EN note mentions local network traffic');
 assert.match(d.note,/not only internet/i,'EN note denies WAN-only reading');
 assert.match(d.note,/PHY/i,'EN note denies PHY speed reading');
 assert.equal(d.role,'group','EN traffic section exposes a group role');
 assert.equal(d.labelledBy,'traffic-heading','EN traffic section is named by its heading');
 assert.equal(d.describedBy,'traffic-note','EN traffic section is described by the meaning note');
 assert.equal(d.meta,'192.0.2.11 · Wi-Fi 5 GHz · Signal: -62 dBm','EN existing details kept');
 assert.equal(d.nameValue,'iPhone','EN name editor keeps its value');
 assert.equal(d.pickerButtons,13,'EN icon picker kept');
 await close();

 d=await details('Zero');
 assert.equal(d.visible,true,'EN: zero traffic row visible');
 assert.equal(d.down,'0 kb/s','EN zero download is a real zero, not unknown');
 assert.equal(d.up,'0 kb/s','EN zero upload is a real zero');
 assert.equal(d.interval,'average over 5 s','EN zero row interval');
 assert.equal(d.emptyShown,false,'EN zero must not show the no-data marker');
 assert.ok(!d.boxText.includes('No data'),'EN zero must not read as No data');
 await close();

 for(const name of ['Legacy','Partial','Bad','Stale','Texty']){
  d=await details(name);
  assert.equal(d.visible,true,`EN: ${name} keeps a visible traffic section`);
  assert.equal(d.heading,'Wi'+NB+'Fi traffic',`EN ${name} heading`);
  assert.equal(d.emptyShown,true,`EN: ${name} shows the no-data marker`);
  assert.equal(d.empty,'No data',`EN: ${name} uses the normal no-data wording`);
  assert.equal(d.rowsShown,false,`EN: ${name} hides the direction rows`);
  assert.equal(d.down,'',`EN: ${name} must not print a rate`);
  assert.equal(d.up,'',`EN: ${name} must not print a rate`);
  noRates(d.boxText,`EN ${name} traffic section`);
  await close();
 }
 for(const name of ['Wired','Offline']){
  d=await details(name);
  assert.equal(d.visible,false,`EN: ${name} hides the traffic section`);
  assert.ok(!d.dialogText.includes('Traffic'),`EN: ${name} dialog must not mention traffic`);
  noRates(d.dialogText,`EN ${name} dialog`);
  assert.equal(d.nameValue,name,`EN: ${name} editors intact`);
  await close();
 }
 d=await details('NoSignal');
 assert.equal(d.visible,true,'EN: traffic is shown independently of RSSI');
 assert.equal(d.meta,'192.0.2.19 · Wi-Fi','EN: missing signal leaves meta unchanged');
 assert.equal(d.down,'1.5 kb/s','EN: 1500 bps formats below 10 kb/s with a decimal');
 assert.equal(d.up,'250 kb/s','EN: 250000 bps formats as 250 kb/s');
 assert.equal(d.interval,'average over 7 s','EN: interval of the RSSI-less row');
 await close();

 // ---------- Russian ----------
 await boot('ru-RU');
 assert.equal(await p.locator('h1').innerText(),'Моя сеть');
 d=await details('iPhone');
 assert.equal(d.visible,true,'RU: traffic section visible for associated Wi-Fi client');
 assert.equal(d.heading,'Трафик Wi'+NB+'Fi','RU heading');
 assert.deepEqual(d.labels,['Скачивание','Отдача'],'RU direction labels');
 assert.equal(d.down,'2,5 Мбит/с','RU download uses a comma and Мбит/с');
 assert.equal(d.up,'125 кбит/с','RU upload uses кбит/с');
 assert.equal(d.interval,'среднее за 3 с','RU interval stated as за … с');
 assert.match(d.note,/локальную сеть/,'RU note mentions local network traffic');
 assert.match(d.note,/не только интернет/,'RU note denies WAN-only reading');
 assert.match(d.note,/PHY/,'RU note denies PHY speed reading');
 assert.equal(d.meta,'192.0.2.11 · Wi-Fi 5 ГГц · Сигнал: -62 dBm','RU existing details kept');
 await close();

 d=await details('Zero');
 assert.equal(d.down,'0 кбит/с','RU zero download');
 assert.equal(d.up,'0 кбит/с','RU zero upload');
 assert.equal(d.interval,'среднее за 5 с','RU zero interval');
 assert.ok(!d.boxText.includes('Нет данных'),'RU zero must not read as Нет данных');
 await close();

 for(const name of ['Legacy','Partial','Bad','Stale','Texty']){
  d=await details(name);
  assert.equal(d.visible,true,`RU: ${name} keeps a visible traffic section`);
  assert.equal(d.empty,'Нет данных',`RU: ${name} uses the normal no-data wording`);
  assert.equal(d.emptyShown,true,`RU: ${name} shows the no-data marker`);
  assert.equal(d.rowsShown,false,`RU: ${name} hides the direction rows`);
  assert.equal(d.down,'',`RU: ${name} must not print a rate`);
  assert.equal(d.up,'',`RU: ${name} must not print a rate`);
  noRates(d.boxText,`RU ${name} traffic section`);
  await close();
 }
 for(const name of ['Wired','Offline']){
  d=await details(name);
  assert.equal(d.visible,false,`RU: ${name} hides the traffic section`);
  assert.ok(!d.dialogText.includes('Трафик'),`RU: ${name} dialog must not mention traffic`);
  await close();
 }
 d=await details('NoSignal');
 assert.equal(d.down,'1,5 кбит/с','RU: decimal comma below 10 kb/s');
 assert.equal(d.up,'250 кбит/с','RU: 250000 bps stays in кбит/с');
 assert.equal(d.interval,'среднее за 7 с','RU: interval of the RSSI-less row');
 await close();

 // ---------- editors and polling stay untouched ----------
 d=await details('iPhone');
 assert.equal(d.nameValue,'iPhone','RU: name editor kept');
 assert.equal(d.pickerButtons,13,'RU: icon picker kept');
 await p.fill('#name','Телефон <дом>');
 await p.locator('#picker button').nth(7).click();
 await p.locator('.primary').click();
 await p.locator('dialog[open]').waitFor({state:'hidden'});
 assert.deepEqual(calls.filter(c=>c[0]==='set').map(c=>c.slice(1)),[['br-lan','02:00:00:00:00:01','Телефон <дом>','watch']],'RU: save payload unchanged');
 await boot('ru-RU');
 d=await details('Телефон <дом>');
 assert.equal(d.heading,'Трафик Wi'+NB+'Fi','RU: saved device keeps the traffic section');
 assert.equal(d.down,'2,5 Мбит/с','RU: saved device keeps both directions');
 const injected=await p.evaluate(()=>document.querySelector('.wrthome-network').shadowRoot.querySelectorAll('дом').length);
 assert.equal(injected,0,'external name is written with textContent, not markup');
 await close();
 assert.deepEqual([...new Set(calls.map(c=>c[0]))].sort(),['list','set'],'only the existing RPC methods are used');
 assert.deepEqual(errors,[],'no page errors');

 // ---------- optional pinned themes ----------
 for(const theme of (process.env.WS_THEME_CSS||'').split(path.delimiter).filter(Boolean)){
  // Undo the save above so the theme pass opens the original iPhone row.
  rows.forEach(r=>{r.alias='';r.override=''});
  await boot('ru-RU');
  await p.addStyleTag({content:fs.readFileSync(theme,'utf8')});
  for(const width of [320,390,1280]){
   await p.setViewportSize({width,height:840});
   for(const dark of [true,false]){
    await p.evaluate(v=>{document.documentElement.dataset.theme=v?'dark':'light';document.documentElement.dataset.darkmode=String(v)},dark);
    await p.locator('.wrthome-network').and(p.locator(`[data-ws-scheme="${dark?'dark':'light'}"]`)).waitFor();
    await tapRow('iPhone');
    const m=await p.evaluate(()=>{
     const root=document.querySelector('.wrthome-network').shadowRoot;
     const box=root.querySelector('#traffic'),dialog=root.querySelector('dialog');
     const lum=c=>c.match(/[\d.]+/g).slice(0,3).map(Number).map(v=>v/255).map(v=>v<.04045?v/12.92:((v+.055)/1.055)**2.4).reduce((s,v,i)=>s+v*[.2126,.7152,.0722][i],0);
     const ratio=el=>{const a=lum(getComputedStyle(el).color),b=lum(getComputedStyle(dialog).backgroundColor);return (Math.max(a,b)+.05)/(Math.min(a,b)+.05)};
     return {down:ratio(root.querySelector('#traffic-down')),note:ratio(root.querySelector('#traffic-note')),
      clipped:box.getBoundingClientRect().right>dialog.getBoundingClientRect().right+1||document.documentElement.scrollWidth>innerWidth,
      width:box.getBoundingClientRect().width};
    });
    assert.ok(m.down>=3,`${theme} at ${width}, dark=${dark}: rate contrast ${m.down}`);
    assert.ok(m.note>=3,`${theme} at ${width}, dark=${dark}: note contrast ${m.note}`);
    assert.equal(m.clipped,false,`${theme} at ${width}, dark=${dark}: traffic section overflows`);
    assert.ok(m.width>0,`${theme} at ${width}, dark=${dark}: traffic section collapsed`);
    await close();
   }
  }
  console.log(`PASS: ${path.basename(theme)}, light/dark, 320/390/1280 px; traffic block contrast and layout`);
 }
 console.log('PASS: offline Chromium synthetic wrtsense.list -> localized download/upload in details only');
} finally {await browser.close()}
})();
