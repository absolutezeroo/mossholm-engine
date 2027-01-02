import {makeCut} from './cut.js';
import {makeFinds} from './finds.js';
import {makeLives} from './lives.js';
import {makeRegions} from './regions.js';
import {noSheds, readSheds} from './sheds.js';
import {NUMBERS, between, tell} from './change.js';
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
// One land, or two to compare. What is shown: 0 this one, 1 the other, 2 what is not the same.
let lands, shown = 0, listed, cut, regions, finds, lives, step, unit, w, h, frame, toastTimer, legendTimer, selected;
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
 cost:['2f6f4f','a9c565','f0d77a','dd8445','a02c3a'],
 change:['2f5fae','86b0d8','eeeadf','e39a7c','b0323a']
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
const now = () => lands[shown===1?1:0];
const wanted = () => shown===2 ? lands : [now()];
async function sampleOf(land,kind,...numbers) {
 return new DataView(await (await request('/map/'+[land.index,kind,seed,...numbers].join('/'))).arrayBuffer());
}
const sample = (...asked) => sampleOf(now(),...asked);
const offset = (i,j) => ((j+1)*row+i+1)*record;
// What the layer tells apart in a land.
const kinds = (land=now()) => ({rock:land.rocks,sheds:land.sheds||noSheds})[$('layer').value] || land.biomes;
const screen = (a,b) => [(a-x)/unit+w/2,(b-z)/unit+h/2];
const world = (u,v) => [Math.floor(x+(u-w/2)*unit),Math.floor(z+(v-h/2)*unit)];
function paint({tile,other,a,b}) {
 const layer=$('layer').value, kind=kinds(), filter=$('filter').value, shade=$('shade').checked, home=shown===2?null:lives.home();
 const style=[layer,filter,shade,shown,home&&[...home],...wanted().map(land=>kinds(land).names.length)].join('/');
 if(tile.style===style) return tile.image;
 const d=tile.data, image=document.createElement('canvas');
 image.width=image.height=side;
 const c=image.getContext('2d'), pixels=c.createImageData(side,side);
 const height=p=>NUMBERS.height.read(d,p), sea=now().meta.sea;
 const compare=shown===2&&between(layer,kind,kinds(lands[1]),ramp);
 for(let j=0;j<side;j++) for(let i=0;i<side;i++) {
   const p=offset(i,j), id=kind.of(d,p,a+i*step,b+j*step), y=height(p)-sea;
   let color=kind.colors[id]||kind.none;
   if(compare) color=compare(d,other.data,p,a+i*step,b+j*step).color;
   else if(layer==='height') color=ramp(layer,y < 0 ? .49+y/250:.5+y/360);
   else if(layer==='rock') color=y>0?color:color.map((v,c)=>v*.45+[8,24,80][c]*.55);
   else if(!['biome','sheds'].includes(layer)) color=ramp(layer,.5+NUMBERS[layer].read(d,p)/1.7);
   if(!compare && d.getUint8(p+1) && ['height','biome'].includes(layer)) color=[59,146,176];
   const slope=(height(p+record)-height(p-record)+height(p+row*record)-height(p-row*record))/step;
   let k=shade?1+clamp(slope*.105,-.30,.22):1;
   if(!compare && filter!=='' && +filter!==id) k*=.34;
   if(home && !home.has(d.getUint8(p))) k*=.34;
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
   const data=await sampleOf(t.land,'tile',t.a,t.b,t.s);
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
 const missing=[];
 for(let b=Math.floor((z-h*unit/2)/span)*span;b<z+h*unit/2;b+=span)
 for(let a=Math.floor((x-w*unit/2)/span)*span;a<x+w*unit/2;a+=span) {
   const [u,v]=screen(a,b).map(Math.round), t={a,b,s:step,u,v};
   const parts=wanted().map(land=>{
     const key=[land.index,seed,a,b,step].join(':'), tile=cache.get(key);
     if(tile) {cache.delete(key);cache.set(key,tile)}
     else missing.push({a,b,s:step,land,key});
     return tile;
   });
   visible.push(t);
   if(parts.every(Boolean)) {
     [t.tile,t.other]=parts;
     ctx.drawImage(paint(t),u,v,span/unit,span/unit);
   }
 }
 const seeking=$('layer').value==='sheds'&&!findSheds();
 const dist=t=>Math.hypot(t.a+span/2-x,t.b+span/2-z);
 for(const t of missing.sort((a,b)=>dist(a)-dist(b))){
   if(inflight>=3) break;
   if(!pending.has(t.key)&&!failures.has(t.key)) load(t);
 }
 $('badge').textContent=missing.some(t=>failures.has(t.key))?'Tile failed · reload to retry':
    missing.length?'Mapping · '+visible.filter(t=>t.tile).length+' / '+visible.length:
    seeking&&wanted().some(land=>land.lost===seed)?'Watersheds failed · reload to retry':
    seeking?'Finding where the whole world drains…':
    'Seed '+seed+'   ·   '+step+' block'+(step===1?'':'s')+' / sample';
 $('find').disabled=!!missing.length || shown===2 || !$('filter').value;
 $('save').disabled=!!missing.length;
 if($('grid').checked && unit<=2) {
   ctx.fillStyle='#13292763';
   for(let a=Math.floor((x-w*unit/2)/32)*32;a<x+w*unit/2;a+=32)ctx.fillRect(Math.round(screen(a,0)[0]),0,1,h);
   for(let b=Math.floor((z-h*unit/2)/32)*32;b<z+h*unit/2;b+=32)ctx.fillRect(0,Math.round(screen(0,b)[1]),w,1);
 }
 if($('layer').value==='sheds') now().sheds?.rivers(ctx,screen,unit,w,h);
 regions.draw(ctx,screen,unit);
 lives.draw(ctx,screen,unit,w,h);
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
 // Two lands are long to hold against each other: once the map rests.
 clearTimeout(legendTimer);
 if(missing.length)$('legend').replaceChildren();
 else if(shown===2)legendTimer=setTimeout(legend,150);
 else legend();
}
function eachSample(fn) {
 const size=step/unit, kind=kinds();
 for(const {a,b,tile,other,u,v} of visible) {
   if(!tile)continue;
   for(let j=0;j<side;j++)for(let i=0;i<side;i++){
     if(u+i*size<0||u+i*size>=w||v+j*size<0||v+j*size>=h)continue;
     const p=offset(i,j), c=a+i*step, d=b+j*step;
     fn(kind.of(tile.data,p,c,d),c,d,tile,other,p);
   }
 }
}
function entry(name,share,color,title){
 const btn=document.createElement('button'), dot=document.createElement('i'), pct=document.createElement('b');
 if(color)dot.style.background='rgb('+color+')';else dot.style.visibility='hidden';
 pct.textContent=share;btn.className='entry';btn.title=title;
 btn.append(dot,name,pct);$('legend').append(btn);
 return btn;
}
function legend(){
 if(shown===2){
   const layer=$('layer').value, kind=kinds(), old=kinds(lands[1]), compare=between(layer,kind,old,ramp), cells=[];
   eachSample((_,a,b,tile,other,p)=>cells.push(compare(tile.data,other.data,p,a,b)));
   $('legend').replaceChildren();
   for(const [name,share,color] of tell(layer,kind,old,cells))entry(name,share,color,name+' · of the visible samples');
   return;
 }
 const counts=new Map(), {names,colors,ids}=kinds();let total=0;
 eachSample(id=>{if(names[id])counts.set(id,(counts.get(id)||0)+1);total++});
 $('legend').replaceChildren();
 for(const [id,n] of [...counts].sort((a,b)=>b[1]-a[1]).slice(0,40)){
   const btn=entry(names[id],(100*n/total).toFixed(1)+'%',colors[id],ids[id]+' · share of visible samples');
   btn.classList.toggle('active',$('filter').value===String(id));
   btn.onclick=()=>{
     const filter=$('filter'), now=filter.value===String(id);
     if(!now&&![...filter.options].some(o=>o.value===String(id)))filter.add(new Option(names[id],id));
     filter.value=now?'':id;schedule();
   };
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
   const {biomes,rocks,sheds}=now();
   ticket.name=biomes.names[d.getUint8(0)];ticket.y=d.getInt32(2,true);
   $('name').textContent=ticket.name;
   $('position').textContent+=' · Ground Y '+d.getInt32(2,true);
   const rock=rocks.names[d.getUint8(11)];
   const shed=sheds?.names[sheds.of(null,0,a,b)];
   $('details').textContent=(rock?'Rock: '+rock+' · ':'')+(shed?'Watershed '+shed.toLowerCase()+' · ':'')+'Chunk '+Math.floor(a/32)+', '+Math.floor(b/32)+
     (d.getUint8(1)?' · Course level '+d.getInt32(6,true):'')+
     (d.getUint8(10)?' · Cave entrance':'');
   if(shown===2){
     const e=await sampleOf(lands[1],'spot',a,b);
     if(selected!==ticket)return;
     const was=lands[1].rocks.names[e.getUint8(11)];
     $('details').textContent+=' · In the other land: '+lands[1].biomes.names[e.getUint8(0)]+', Ground Y '+e.getInt32(2,true)+(was?', '+was:'');
   }
   $('pin').style.display=$('cuts').style.display='flex';
 } catch(e){if(selected===ticket)$('name').textContent=e.message}
}
const pinKey=()=>JSON.stringify(['mossholm-atlas',lands[0].meta.version,lands[0].meta.packs,seed]);
// In an element, or in the one of this id.
function list(target,items,remove) {
 const box=typeof target==='string'?$(target):target;
 box.replaceChildren();
 for(const p of items) {
   const row=document.createElement('div'), btn=document.createElement('button');
   row.className='row';btn.textContent=p.name+' · '+p.x+', '+p.z;
   btn.onclick=()=>locate(p.x,p.z);row.append(btn);
   if(remove){
     const del=document.createElement('button');del.textContent='×';del.title='Remove pin';
     del.onclick=()=>savePins(items.filter(item=>item!==p));row.append(del);
   }
   box.append(row);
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
 for(const land of lands){land.sheds=null;land.sought=''}
 closeCard();cut.close();regions.clear();finds.clear();lives.clear();noScan();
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
     $('ramp').firstElementChild.style.background='linear-gradient(90deg,#'+ramps[shown===2?'change':key].join(',#')+')';
     $('ramp').lastElementChild.textContent=shown===2?'Lower here · Higher here':key==='height'?'Below sea · Sea · Peaks':'Low                 →                 High';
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
 const cutHere=plane=>()=>{const {x,y,z}=selected;closeCard();cut.open(landKey(),x,y-24,z,plane);over(x,z)};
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
   const url=location.href.split('#')[0]+'#'+new URLSearchParams({seed,x,z,zoom,shown,layer:$('layer').value,filter:$('filter').value});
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
     const said=(land,tile)=>{
       const of=what=>what?.names[what.of(tile,p,a,b)], kind=kinds(land);
       return (of(kind)||of(land.biomes))+' · Y ≈ '+NUMBERS.height.read(tile,p);
     };
     text+=' · '+said(now(),d);
     if(shown===2)text+=' | Other: '+said(lands[1],t.other.data);
   }
   $('cursor').textContent=text+regions.at(a,b);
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
 $('filter').disabled=shown===2;
 if(listed===kinds())return;
 listed=kinds();
 $('finder').textContent=title;
 $('filter').replaceChildren(new Option(all,''),...names.slice(0,60).map((n,i)=>new Option(n,i)));
}
const pretty=id=>id.split(':').pop().replaceAll('_',' ').replace(/^./,s=>s.toUpperCase());
function told(ids,at,palette,title,all){
 const of=(d,p)=>d.getUint8(p+at);
 const colors=ids.map((id,i)=>{
   const known=palette[id.split(':').pop()];
   return known?rgb(known):[80+i*67%150,75+i*31%150,60+i*107%170];
 });
 return {ids,of,title,all,colors,none:[70,70,70],names:ids.map(pretty)};
}
const landKey=()=>now().index+'/'+seed;
function noScan(){mouths=[];scanId++;$('scan').disabled=false;$('caves').replaceChildren()}
// The watersheds of what is shown: asked once for a seed, and whether they are all there.
function findSheds(){
 for(const land of wanted()){
   if(land.sheds||land.sought===seed)continue;
   const own=land.sought=seed;
   sampleOf(land,'sheds').then(data=>{
     if(seed!==own)return;
     land.sheds=readSheds(data);
     if(!land.sheds.ids.length)toast('No watercourse in this land');
     fillFilter();schedule();
   }).catch(e=>{land.lost=own;toast(e.message);schedule()});
 }
 return wanted().every(land=>land.sheds);
}
function show(which){
 shown=which;
 closeCard();noScan();regions.clear();regions.ores();finds.clear();lives.creatures();lives.clear();fillFilter();
 cut.see(landKey());
 $('layer').onchange();
}
async function start(){
 const metas=await (await request('/meta')).json();
 lands=metas.map((meta,index)=>({
   index,meta,sheds:null,sought:'',
   biomes:told(meta.biomes,0,biomeColors,'Biome finder','All biomes'),
   rocks:told(meta.provinces,12,rockColors,'Province finder','All provinces')
 }));
 const {meta,biomes}=lands[0];
 if(!lands.some(land=>land.rocks.ids.length))$('layer').querySelector('[value=rock]').remove();
 $('lands').hidden=lands.length<2;
 if(lands.length>1){
   $('shown').options[1].textContent='The other: '+lands[1].meta.name;
   if(['1','2'].includes(args.get('shown')))shown=+args.get('shown');
   $('shown').value=shown;
   $('shown').onchange=()=>show(+$('shown').value);
 }
 cut=makeCut({sample,meta:()=>now().meta,pretty,toast,changed:schedule,go:over});
 regions=makeRegions({sample:sampleOf,lands:wanted,pretty,toast,ramp,ramps,list,changed:schedule,view:()=>({x,z,unit})});
 regions.ores();
 finds=makeFinds({sample,pretty,list});
 lives=makeLives({sample,pretty,marker,creatures:()=>now().meta.creatures,view:()=>({x,z}),changed:schedule,go:locate});
 lives.creatures();
 $('version').textContent='Worldgen '+meta.version+' · '+biomes.names.length+' biomes · '+(meta.packs.join(', ')||'Base world')+' · Surface estimates. Click for exact ground.';
 controls();
 if([...$('layer').options].some(o=>o.value===args.get('layer')))$('layer').value=args.get('layer');
 $('layer').onchange();
 if([...$('filter').options].some(o=>o.value===args.get('filter')))$('filter').value=args.get('filter');
 changeSeed();
}
start().catch(e=>$('badge').textContent=e.message);
