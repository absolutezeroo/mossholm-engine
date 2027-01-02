import {makeCut} from './cut.js';
import {makeCost} from './cost.js';
const $ = id => document.getElementById(id);
const canvas = $('map'), ctx = canvas.getContext('2d');
// Cells of a tile and of its halo, and the bytes of each.
const side = 64, row = 66, record = 13, limit = 15000000;
const clamp = (n, low, high) => Math.min(high, Math.max(low, n));
const cleanSeed = s => /^\d{1,20}$/.test(s) && BigInt(s) < 2n ** 64n;
const args = new URLSearchParams(location.hash.slice(1));
let seed = cleanSeed(args.get('seed')) ? String(BigInt(args.get('seed'))) : '42';
let x = +args.get('x') || 0, z = +args.get('z') || 0;
let zoom = clamp(args.has('zoom') && Number.isInteger(+args.get('zoom')) ? +args.get('zoom') : 4, -4, 10);
let meta, biomes, rocks, listed, cut, cost, step, unit, w, h, frame, toastTimer, selected;
let pins = [], mouths = [], scanId = 0, visible = [], inflight = 0;
const cache = new Map(), pending = new Set(), failures = new Map();
const biomeColors = {
 plains:'a5c274', desert:'ebcd84', cherry_grove:'de9da8', mountains:'948e7c',
 snowy_peaks:'f4f3e7', alpine_forest:'477264', alpine_meadow:'9cb884',
 foothills:'a7a26e', forest:'5a914f', birch_forest:'84ab60', dark_forest:'305b46',
 taiga:'427865', snowy_taiga:'a2beb2', savanna:'c9b353', jungle:'22794e',
 flood_plain:'90b265', marsh:'648f70', bog:'646e4d', glacier:'d2ebed',
 oasis:'54b981', delta:'659873', mangrove_delta:'376e5c', warm_sea:'369897',
 sea:'347b96', cold_sea:'487797', frozen_sea:'99cbdc', deep_warm_sea:'236571',
 deep_sea:'225272', deep_cold_sea:'294463', deep_frozen_sea:'6289ac'
};
const rockColors = {
 old_basin:'cfae74', granite_massif:'bd7a6c', white_karst:'e9e7d8', ash_lands:'66606b', grey_shield:'8a9fa6'
};
const rgb = hex => hex.match(/../g).map(v => parseInt(v,16));
const ramps = {
 temp:['425b99','9bc4db','f0e2b9','d8874b','983c39'],
 rain:['bd8844','ebd894','8fbd84','408e86','174668'],
 erosion:['695475','a78893','eddbbb','8abdba','357484'],
 height:['102f56','3a88a1','aec874','8e795e','ffffff'],
 cost:['2f6f4f','a9c565','f0d77a','dd8445','a02c3a']
};
const rampColors = Object.fromEntries(Object.entries(ramps).map(([k,a])=>[k,a.map(rgb)]));
function ramp(key, value) {
 const t = clamp(value*4,0,3.9999), i = Math.floor(t), a = rampColors[key];
 return a[i].map((v,c)=>v+(a[i+1][c]-v)*(t-i));
}
function toast(msg) {
 clearTimeout(toastTimer);
 $('toast').textContent=msg; $('toast').hidden=false;
 toastTimer=setTimeout(()=>$('toast').hidden=true,3600);
}
async function request(path) {
 const r=await fetch(path);
 if(!r.ok) throw Error('Map unavailable · check the host terminal');
 return r;
}
async function sample(kind,...numbers) {
 return new DataView(await (await request('/map/'+[kind,seed,...numbers].join('/'))).arrayBuffer());
}
const offset = (i,j) => ((j+1)*row+i+1)*record;
// What the layer tells apart, by the byte of a cell that says which.
const kinds = () => $('layer').value==='rock' ? rocks : biomes;
const screen = (a,b) => [(a-x)/unit+w/2,(b-z)/unit+h/2];
const world = (u,v) => [Math.floor(x+(u-w/2)*unit),Math.floor(z+(v-h/2)*unit)];
function paint(tile) {
 const layer=$('layer').value, kind=kinds(), filter=$('filter').value, shade=$('shade').checked;
 const style=[layer,filter,shade].join('/');
 if(tile.style===style) return tile.image;
 const d=tile.data, image=document.createElement('canvas');
 image.width=image.height=side;
 const c=image.getContext('2d'), pixels=c.createImageData(side,side);
 const height=p=>d.getInt32(p+2,true);
 for(let j=0;j<side;j++) for(let i=0;i<side;i++) {
   const p=offset(i,j), id=d.getUint8(p+kind.at), y=height(p)-meta.sea;
   let color=kind.colors[id]||[70,70,70];
   if(layer==='height') color=ramp(layer,y < 0 ? .49+y/250:.5+y/360);
   else if(layer==='rock') color=y>0?color:color.map((v,c)=>v*.45+[8,24,80][c]*.55);
   else if(layer!=='biome') color=ramp(layer,.5+d.getInt16(p+({temp:6,rain:8,erosion:10})[layer],true)/17000);
   if(d.getUint8(p+1) && ['height','biome'].includes(layer)) color=[59,146,176];
   const slope=(height(p+record)-height(p-record)+height(p+row*record)-height(p-row*record))/step;
   let k=shade?1+clamp(slope*.105,-.30,.22):1;
   if(filter!=='' && +filter!==id) k*=.34;
   const dest=(j*side+i)*4;
   for(let ch=0;ch<3;ch++) pixels.data[dest+ch]=color[ch]*k;
   pixels.data[dest+3]=255;
 }
 c.putImageData(pixels,0,0);
 tile.image=image; tile.style=style;
 return image;
}
function schedule(){
 if(!frame) frame=requestAnimationFrame(draw);
}
async function load(t) {
 pending.add(t.key); inflight++;
 try {
   const data=await sample('tile',t.a,t.b,t.s);
   if(data.byteLength!==row*row*record) throw Error('Incompatible atlas worker');
   cache.set(t.key,{data});
   if(cache.size>512) cache.delete(cache.keys().next().value);
 } catch(e) {failures.set(t.key,true);toast(e.message)}
 finally {pending.delete(t.key); inflight--;schedule()}
}
function marker(a,b,color,label) {
 const [u,v]=screen(a+.5,b+.5);
 ctx.fillStyle=color;ctx.strokeStyle='#07141b';ctx.lineWidth=2;
 // Stepped lozenge, like the centre of the pack's flourish.
 ctx.fillStyle='#07141b';
 for(let i=-4;i<=4;i++) {
   const half=2*(4-Math.abs(i));
   ctx.fillRect(Math.round(u)-half-1,Math.round(v)+2*i-1,2*half+3,4);
 }
 ctx.fillStyle=color;
 for(let i=-3;i<=3;i++) {
   const half=2*(3-Math.abs(i));
   ctx.fillRect(Math.round(u)-half,Math.round(v)+2*i,half*2+1,2);
 }
 if(label){
   ctx.font='15px "Fira Mono", monospace';ctx.lineWidth=3;
   ctx.strokeText(label,u+10,v+4);ctx.fillText(label,u+10,v+4);
 }
}
function draw() {
 frame=0;
 w=canvas.width=canvas.clientWidth;h=canvas.height=canvas.clientHeight;
 unit=2**zoom/4;step=Math.max(1,2**zoom);
 const span=side*step;
 ctx.imageSmoothingEnabled=false;
 visible=[];
 for(let b=Math.floor((z-h*unit/2)/span)*span;b<z+h*unit/2;b+=span)
 for(let a=Math.floor((x-w*unit/2)/span)*span;a<x+w*unit/2;a+=span) {
   const key=[seed,a,b,step].join(':'), tile=cache.get(key);
   const [u,v]=screen(a,b).map(Math.round);
   const t={a,b,key,s:step,tile,u,v};
   visible.push(t);
   if(tile) {
     cache.delete(key);cache.set(key,tile);
     ctx.drawImage(paint(tile),u,v,span/unit,span/unit);
   }
 }
 const missing=visible.filter(t=>!t.tile);
 const dist=t=>Math.hypot(t.a+span/2-x,t.b+span/2-z);
 for(const t of missing.sort((a,b)=>dist(a)-dist(b))){
   if(inflight>=3) break;
   if(!pending.has(t.key)&&!failures.has(t.key)) load(t);
 }
 $('badge').textContent=missing.some(t=>failures.has(t.key))?'Tile failed · reload to retry':
    missing.length?'Mapping · '+(visible.length-missing.length)+' / '+visible.length:
    'Seed '+seed+'   ·   '+step+' block'+(step===1?'':'s')+' / sample';
 $('find').disabled=!!missing.length || !$('filter').value;
 $('save').disabled=!!missing.length;
 if($('grid').checked && unit<=2) {
   ctx.fillStyle='#13292763';
   for(let a=Math.floor((x-w*unit/2)/32)*32;a<x+w*unit/2;a+=32)ctx.fillRect(Math.round(screen(a,0)[0]),0,1,h);
   for(let b=Math.floor((z-h*unit/2)/32)*32;b<z+h*unit/2;b+=32)ctx.fillRect(0,Math.round(screen(0,b)[1]),w,1);
 }
 cost.draw(ctx,screen,unit);
 const line=cut.line();
 if(line) {
   const [a,b]=screen(line[0],line[1]), [c,d]=screen(line[2],line[3]);
   ctx.fillStyle='#07141b';ctx.fillRect(a-2,b-2,c-a+5,d-b+5);
   ctx.fillStyle='#ffdd9c';ctx.fillRect(a,b,c-a+1,d-b+1);
 }
 for(const p of mouths)marker(p.x,p.z,'#ffa68f','');
 for(const p of pins)marker(p.x,p.z,'#fff1cf',p.name);
 if(selected)marker(selected.x,selected.z,'#ffdd9c','');
 ctx.fillStyle='#fff1cf';ctx.shadowColor='#07141b';ctx.shadowBlur=2;
 ctx.fillRect(w/2-7,h/2,15,1);ctx.fillRect(w/2,h/2-7,1,15);ctx.shadowBlur=0;
 const len=2**Math.floor(Math.log2(Math.min(110,w/5)*unit));
 $('scale').textContent=len+' blocks';$('scale').style.width=len/unit+'px';
 if(!missing.length)legend();else $('legend').replaceChildren();
}
function eachSample(fn) {
 const size=step/unit, {at}=kinds();
 for(const {a,b,tile,u,v} of visible) {
   if(!tile)continue;
   for(let j=0;j<side;j++)for(let i=0;i<side;i++){
     if(u+i*size<0||u+i*size>=w||v+j*size<0||v+j*size>=h)continue;
     fn(tile.data.getUint8(offset(i,j)+at),a+i*step,b+j*step);
   }
 }
}
function legend(){
 const counts=new Map(), {names,colors,ids}=kinds();let total=0;
 eachSample(id=>{if(names[id])counts.set(id,(counts.get(id)||0)+1);total++});
 $('legend').replaceChildren();
 for(const [id,n] of [...counts].sort((a,b)=>b[1]-a[1])){
   const btn=document.createElement('button'), dot=document.createElement('i'), pct=document.createElement('b');
   dot.style.background='rgb('+colors[id]+')';
   pct.textContent=(100*n/total).toFixed(1)+'%';
   btn.className='entry'+($('filter').value===String(id)?' active':'');
   btn.append(dot,names[id],pct);
   btn.title=ids[id]+' · share of visible samples';
   btn.onclick=()=>{$('filter').value=$('filter').value===String(id)?'':id;schedule()};
   $('legend').append(btn);
 }
}
function move(a,b,next=zoom) {
 x=clamp(a,-limit,limit);z=clamp(b,-limit,limit);zoom=clamp(next,-4,10);
 $('x').value=Math.floor(x);$('z').value=Math.floor(z);
 schedule();
}
function zoomAt(delta,u=w/2,v=h/2) {
 const next=clamp(zoom+delta,-4,10), diff=(2**zoom-2**next)/4;
 move(x+(u-w/2)*diff,z+(v-h/2)*diff,next);
}
function closeCard(){selected=null;$('card').hidden=true;schedule()}
function locate(a,b) {
 document.querySelector('aside').classList.remove('open');
 move(a,b);inspect(a,b);
}
async function inspect(a,b){
 const ticket=selected={x:a,z:b};
 schedule();$('card').hidden=false;$('name').textContent='Reading terrain…';
 $('note').value='';$('details').textContent='';$('pin').style.display=$('cuts').style.display='none';
 $('position').textContent='X '+a+' · Z '+b;
 try {
   const d=await sample('spot',a,b);
   if(selected!==ticket)return;
   ticket.name=biomes.names[d.getUint8(0)];ticket.y=d.getInt32(2,true);
   $('name').textContent=ticket.name;
   $('position').textContent+=' · Ground Y '+d.getInt32(2,true);
   const rock=rocks.names[d.getUint8(11)];
   $('details').textContent=(rock?'Rock: '+rock+' · ':'')+'Chunk '+Math.floor(a/32)+', '+Math.floor(b/32)+
     (d.getUint8(1)?' · Course level '+d.getInt32(6,true):'')+
     (d.getUint8(10)?' · Cave entrance':'');
   $('pin').style.display=$('cuts').style.display='flex';
 } catch(e){if(selected===ticket)$('name').textContent=e.message}
}
const pinKey=()=>JSON.stringify(['mossholm-atlas',meta.version,meta.packs,seed]);
function list(target,items,remove) {
 $(target).replaceChildren();
 for(const p of items) {
   const row=document.createElement('div'), btn=document.createElement('button');
   row.className='row';btn.textContent=p.name+' · '+p.x+', '+p.z;
   btn.onclick=()=>locate(p.x,p.z);row.append(btn);
   if(remove){
     const del=document.createElement('button');del.textContent='×';del.title='Remove pin';
     del.onclick=()=>savePins(items.filter(item=>item!==p));row.append(del);
   }
   $(target).append(row);
 }
}
function showPins(){
 list('pins',pins,true);$('count').textContent=pins.length;
 if(!pins.length)$('pins').textContent='Click a location to save a pin.';
 schedule();
}
function savePins(items){
 pins=items;showPins();
 try{localStorage.setItem(pinKey(),JSON.stringify(items))}catch{toast('Pins available in this tab only')}
}
function changeSeed(){
 $('seed').value=seed;
 closeCard();cut.close();cost.clear();mouths=[];scanId++;$('scan').disabled=false;$('caves').replaceChildren();
 try{pins=JSON.parse(localStorage.getItem(pinKey())||'[]')}catch{pins=[]}
 showPins();move(x,z);
}
function controls(){
 $('world').onsubmit=e=>{
   e.preventDefault();
   const s=$('seed').value;
   if(!cleanSeed(s))return toast('Seed range 0 – 18446744073709551615');
   seed=String(BigInt(s));changeSeed();
 };
 $('random').onclick=()=>{$('seed').value=crypto.getRandomValues(new BigUint64Array(1))[0].toString()};
 $('goto').onsubmit=e=>{e.preventDefault();locate(+$('x').value,+$('z').value)};
 $('close').onclick=closeCard;
 $('pin').onsubmit=e=>{
   e.preventDefault();if(!selected?.name)return;
   savePins([{...selected,name:$('note').value.trim()||selected.name},
    ...pins.filter(p=>p.x!==selected.x||p.z!==selected.z)]);
   closeCard();toast('Pin saved');
 };
 $('menu').onclick=()=>document.querySelector('aside').classList.toggle('open');
 $('home').onclick=()=>{move(0,0,4);closeCard()};
 $('plus').onclick=()=>zoomAt(-1);$('minus').onclick=()=>zoomAt(1);
 $('grid').onchange=()=>{if(unit>2&&$('grid').checked)toast('Zoom in to see the 32-block grid');schedule()};
 $('shade').onchange=$('filter').onchange=schedule;
 $('layer').onchange=()=>{
   const key=$('layer').value;
   fillFilter();
   $('ramp').hidden=!ramps[key];
   if(ramps[key]){
     $('ramp').firstElementChild.style.background='linear-gradient(90deg,#'+ramps[key].join(',#')+')';
     $('ramp').lastElementChild.textContent=key==='height'?'Below sea · Sea · Peaks':'Low                 →                 High';
   }
   schedule();
 };
 $('find').onclick=()=>{
   let best=Infinity,point;
   eachSample((id,a,b)=>{
     if(id!==+$('filter').value)return;
     const dist=Math.hypot(a-x,b-z);
     if(dist<best){point=[a,b];best=dist}
   });
   if(point)locate(...point);else toast('No visible sample · zoom out or move the map');
 };
 const cutHere=plane=>()=>{const {x,y,z}=selected;closeCard();cut.open(seed,x,y-24,z,plane);over(x,z)};
 $('cutx').onclick=cutHere(0);$('cutz').onclick=cutHere(1);
 $('scan').onclick=async()=>{
   const id=++scanId,a=Math.floor(x),b=Math.floor(z);
   $('scan').disabled=true;$('caves').textContent='Scanning…';
   try{
     const d=await sample('mouths',a,b);
     if(scanId!==id)return;
     mouths=[];
     // A mouth cut by the edge of the scan goes on past what was counted.
     for(let i=0;i<d.byteLength;i+=13) {
       const open=d.getUint32(i+8,true)+(d.getUint8(i+12)?'+':'');
       mouths.push({x:d.getInt32(i,true),z:d.getInt32(i+4,true),name:open+(open==='1'?' block open':' blocks open')});
     }
     list('caves',mouths,false);
     $('caves').prepend(mouths.length+(mouths.length===1?' opening':' openings')+' near '+a+', '+b);
     schedule();
   }catch(e){if(scanId===id)$('caves').textContent=e.message}
   finally{if(scanId===id)$('scan').disabled=false}
 };
 $('link').onclick=async()=>{
   const url=location.href.split('#')[0]+'#'+new URLSearchParams({seed,x,z,zoom,layer:$('layer').value,filter:$('filter').value});
   try{await navigator.clipboard.writeText(url);toast('Local view link copied')}
   catch{prompt('Local view link',url)}
 };
 $('save').onclick=()=>{
   const a=document.createElement('a');a.download='Mossholm-'+seed+'-'+$('layer').value+'-'+Math.floor(x)+'-'+Math.floor(z)+'.png';
   a.href=canvas.toDataURL();a.click();
 };
 let drag;
 canvas.onpointerdown=e=>{
   if(e.button!==0)return;
   canvas.setPointerCapture(e.pointerId);drag={u:e.offsetX,v:e.offsetY,x,z};
 };
 canvas.onpointermove=e=>{
   if(drag)move(drag.x+(drag.u-e.offsetX)*unit,drag.z+(drag.v-e.offsetY)*unit);
   const [a,b]=world(e.offsetX,e.offsetY);
   const t=visible.find(t=>a>=t.a&&a<t.a+64*t.s&&b>=t.b&&b<t.b+64*t.s);
   let text='X '+a+'   Z '+b;
   if(t?.tile){
     const p=offset(Math.floor((a-t.a)/t.s),Math.floor((b-t.b)/t.s)),d=t.tile.data;
     const rock=kinds()===rocks&&rocks.names[d.getUint8(p+rocks.at)];
     text+=' · '+(rock||biomes.names[d.getUint8(p)])+' · Y ≈ '+d.getInt32(p+2,true);
   }
   $('cursor').textContent=text+cost.at(a,b);
 };
 canvas.onpointerup=e=>{
   if(drag&&Math.hypot(drag.u-e.offsetX,drag.v-e.offsetY)<4)inspect(...world(e.offsetX,e.offsetY));
   drag=null;
 };
 canvas.onpointercancel=()=>{drag=null};
 canvas.onwheel=e=>{e.preventDefault();zoomAt(Math.sign(e.deltaY),e.offsetX,e.offsetY)};
 canvas.onkeydown=e=>{
   const d=64*unit;
   const shift={ArrowLeft:[-d,0],ArrowRight:[d,0],ArrowUp:[0,-d],ArrowDown:[0,d]}[e.key];
   if(shift)move(x+shift[0],z+shift[1]);
   if(e.key==='Enter')inspect(Math.floor(x),Math.floor(z));
   if(e.key==='Escape')closeCard();
 };
 window.onresize=()=>{schedule();cut.schedule()};
 document.fonts?.ready.then(schedule);
 document.addEventListener?.('keydown', e=>{
   if(e.key==='Escape') {
     document.querySelector('aside').classList.remove('open');
     closeCard();
   }
 });
}
// The place in the middle of what the cut leaves of the map.
const over=(a,b)=>move(a,b+$('cut').clientHeight/2*unit);
// The list of the finder is that of what the layer tells apart.
function fillFilter(){
 const {names,all,title}=kinds();
 if(listed===kinds())return;
 listed=kinds();
 $('finder').textContent=title;
 $('filter').replaceChildren(new Option(all,''),...names.map((n,i)=>new Option(n,i)));
}
const pretty=id=>id.split(':').pop().replaceAll('_',' ').replace(/^./,s=>s.toUpperCase());
function told(ids,at,palette,title,all){
 const colors=ids.map((id,i)=>{
   const known=palette[id.split(':').pop()];
   return known?rgb(known):[80+i*67%150,75+i*31%150,60+i*107%170];
 });
 return {ids,at,title,all,colors,names:ids.map(pretty)};
}
async function start(){
 meta=await (await request('/meta')).json();
 biomes=told(meta.biomes,0,biomeColors,'Biome finder','All biomes');
 rocks=told(meta.provinces,12,rockColors,'Province finder','All provinces');
 if(!rocks.ids.length)$('layer').querySelector('[value=rock]').remove();
 cut=makeCut({sample,meta,pretty,toast,changed:schedule,go:over});
 cost=makeCost({sample,toast,ramp,list,changed:schedule,view:()=>({x,z,unit})});
 $('costramp').firstElementChild.style.background='linear-gradient(90deg,#'+ramps.cost.join(',#')+')';
 $('version').textContent='Worldgen '+meta.version+' · '+biomes.names.length+' biomes · '+(meta.packs.join(', ')||'Base world')+' · Surface estimates. Click for exact ground.';
 controls();
 if([...$('layer').options].some(o=>o.value===args.get('layer')))$('layer').value=args.get('layer');
 $('layer').onchange();
 if([...$('filter').options].some(o=>o.value===args.get('filter')))$('filter').value=args.get('filter');
 changeSeed();
}
start().catch(e=>$('badge').textContent=e.message);
