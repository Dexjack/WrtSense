// Offline fixture bridge only: real Rust child processes, no LuCI or HTTP required.
const {chromium}=require('playwright-core'),fs=require('fs'),os=require('os'),path=require('path'),assert=require('node:assert/strict'),{execFileSync}=require('child_process');
(async()=>{
const dir=fs.mkdtempSync(path.join(os.tmpdir(),'ws-view-'));
const mac='02:00:00:00:00:01';
for(const [file,data] of Object.entries({leases:'',neighbors:'',stations:`${mac}\t1\t1\t-62\t5180\n`,reservations:`${mac}\tAnna-iPhone\n`}))fs.writeFileSync(path.join(dir,file),data);
const command=process.argv.slice(2);
const call=(...args)=>execFileSync(command[0],[...command.slice(1),...args],{encoding:'utf8'});
const browser=await chromium.launch({executablePath:'/usr/bin/chromium',args:['--no-sandbox']});
try{
 const p=await browser.newPage({offline:true,viewport:{width:390,height:840},hasTouch:true,isMobile:true});p.setDefaultTimeout(3000);
 const errors=[];p.on('pageerror',e=>errors.push(e.message));
 await p.exposeFunction('invoke',(method,...params)=>{
 if(method==='list')return JSON.parse(call('snapshot',dir,'br-lan','100'));
 assert.equal(method,'set');assert.equal(params[0],'br-lan');assert.equal(params[1],mac);
 call('set',dir,...params);return {ok:true};});
 const js=fs.readFileSync('luci/network.js','utf8');
 let lang='en';
 async function open(){await p.reload();await p.evaluate(value=>{
 document.documentElement.lang=value;
 const meta=document.createElement('meta');meta.name='viewport';meta.content='width=device-width, initial-scale=1';document.head.append(meta);
 },lang);await p.evaluate(async code=>{
 const view=new Function('view','rpc',code)({extend:x=>x},{declare:({method})=>(...args)=>window.invoke(method,...args)});
 document.body.replaceChildren(view.render(await view.load()));},js);}
 await open();assert.equal(await p.locator('h1').innerText(),'My Network');
 assert.match(await p.locator('.row small').innerText(),/Wi-Fi 5 GHz/);
 assert.match(await p.locator('.row').getAttribute('aria-label'),/Signal: -62 dBm/);
 await p.selectOption('#ws-language','ru');assert.equal(await p.locator('h1').innerText(),'Моя сеть');
 await p.selectOption('#ws-language','auto');assert.equal(await p.locator('h1').innerText(),'My Network');
 lang='ru-RU';await open();
 assert.equal(await p.locator('h1').innerText(),'Моя сеть');
 await p.selectOption('#ws-language','en');assert.equal(await p.locator('h1').innerText(),'My Network');
 await p.selectOption('#ws-language','auto');const row=p.locator('.row');assert.equal(await row.count(),1);assert.match(await row.innerText(),/Anna-iPhone/);
 assert.match(await row.locator('small').innerText(),/Wi-Fi 5 ГГц/);
 assert.equal(await row.locator('.ws-signal [data-lit]').count(),3);
 await row.tap();assert.match(await p.locator('#meta').innerText(),/Сигнал: -62 dBm/);
 await p.fill('#name','Телефон <дом>');await p.locator('#picker button').nth(7).tap();await p.tap('.primary');await p.waitForSelector('dialog[open]',{state:'hidden'});
 await open();assert.match(await row.getAttribute('aria-label'),/Телефон <дом>, Часы/);assert.equal(await p.locator('дом').count(),0);
 await row.tap();await p.getByRole('button',{name:'IoT · Умный дом',exact:true}).tap();
 await p.tap('.primary');await p.waitForSelector('dialog[open]',{state:'hidden'});
 await open();assert.match(await row.getAttribute('aria-label'),/Телефон <дом>, IoT · Умный дом/);
 await row.tap();await p.tap('#reset');await p.tap('.primary');await p.waitForSelector('dialog[open]',{state:'hidden'});await open();assert.match(await row.getAttribute('aria-label'),/Anna-iPhone, Телефон/);assert.deepEqual(errors,[]);
 fs.writeFileSync(path.join(dir,'leases'),`200 ${mac} 192.0.2.9 Anna-iPhone *\n`);
 fs.writeFileSync(path.join(dir,'stations'),'02:00:00:00:00:02\t1\t1\t0\t2412\n');
 await p.locator('.row').nth(1).waitFor({timeout:13500});
 assert.match(await p.locator('nav').innerText(),/Все 2/);
 assert.equal(await p.locator('.ws-signal').count(),0);
 assert.match(await p.locator('.row').nth(1).locator('small').innerText(),/Wi-Fi 2,4 ГГц/);
 assert.deepEqual(errors,[]);
 console.log('PASS: offline Chromium -> snapshot; signal, band, refresh, name, icon, reset');
 if(process.env.WS_WITH_TRAFFIC==='1'){
  const ram=path.join(dir,'ram');fs.mkdirSync(ram,{mode:0o700});
  delete process.env.WRTSENSE_READONLY;process.env.WRTSENSE_RAM=ram;
  fs.writeFileSync(path.join(dir,'stations'),`${mac}\t1\t1\t-62\t5180\n`);
  const counters=(rx,tx)=>fs.writeFileSync(path.join(dir,'traffic'),`${mac}\tws5\t1\t${rx}\t${tx}\n`);
  counters(1000,2000);
  const [first]=JSON.parse(call('snapshot',dir,'br-lan','100')).devices;
  assert.equal(first.download_bps,null);
  await new Promise(resolve=>setTimeout(resolve,1300));
  counters(1000,252000);
  // Capture the real response loaded by the view, including its measured gap.
  let latest;
  await p.exposeFunction('invokeTraffic',()=>latest=JSON.parse(call('snapshot',dir,'br-lan','100')));
  await p.reload();await p.evaluate(async code=>{
   document.documentElement.lang='en';
   const view=new Function('view','rpc',code)({extend:x=>x},{declare:()=>()=>window.invokeTraffic()});
   document.body.replaceChildren(view.render(await view.load()));
  },js);
  assert.equal(latest.devices[0].upload_bps,0);
  const interval=latest.devices[0].traffic_interval_seconds;
  assert.ok(Number.isInteger(interval)&&interval>=1&&interval<=3);
  assert.equal(latest.devices[0].download_bps,Math.floor(2_000_000/interval));
  await p.locator('.row').first().tap();
  assert.equal(await p.locator('#traffic-note').count(),0);
  assert.equal(await p.locator('#traffic-up').innerText(),'0 kb/s');
  assert.equal(await p.locator('#traffic-down').innerText(),({1:'2 Mb/s',2:'1 Mb/s',3:'667 kb/s'})[interval]);
  assert.equal(await p.locator('#traffic-interval').innerText(),`average over ${interval} s`);
  delete process.env.WRTSENSE_RAM;
  console.log('PASS: Chromium card -> live Rust snapshot -> Wi-Fi byte deltas (unequal directions)');
 }
 for(const theme of (process.env.WS_THEME_CSS||'').split(path.delimiter).filter(Boolean)){
  fs.writeFileSync(path.join(dir,'stations'),`${mac}\t1\t1\t-62\t5180\n`);
  await open();await p.addStyleTag({content:fs.readFileSync(theme,'utf8')});
  for(const width of [320,390,1280]){
   await p.setViewportSize({width,height:840});
   for(const dark of [true,false,true]){
    await p.evaluate(d=>{document.documentElement.dataset.theme=d?'dark':'light';document.documentElement.dataset.darkmode=String(d);},dark);
    await p.locator('.wrthome-network').and(p.locator(`[data-ws-scheme="${dark?'dark':'light'}"]`)).waitFor();
    const [ratio,clipped]=await p.locator('.ws-signal').evaluate(svg=>{
     const luminance=c=>c.match(/[\d.]+/g).slice(0,3).map(Number).map(v=>v/255).map(v=>v<.04045?v/12.92:((v+.055)/1.055)**2.4).reduce((s,v,i)=>s+v*[.2126,.7152,.0722][i],0);
     const a=luminance(getComputedStyle(svg).color),b=luminance(getComputedStyle(svg.closest('section')).backgroundColor);
     return [(Math.max(a,b)+.05)/(Math.min(a,b)+.05),svg.getBoundingClientRect().right>svg.closest('.row').getBoundingClientRect().right||document.documentElement.scrollWidth>innerWidth];
    });
    assert.ok(ratio>=3,`${theme} at ${width}, dark=${dark}: indicator contrast ${ratio}`);
    assert.equal(clipped,false,`${theme} at ${width}, dark=${dark}: overflow`);
    await p.locator('.row').tap();assert.match(await p.locator('#meta').innerText(),/Сигнал: -62 dBm/);await p.locator('#close').tap();
   }
  }
  console.log(`PASS: ${path.basename(theme)}, light/dark, 320/390/1280 px; signal contrast and dialog`);
 }
 assert.deepEqual(errors,[]);
} finally {await browser.close();fs.rmSync(dir,{recursive:true,force:true})}
})()