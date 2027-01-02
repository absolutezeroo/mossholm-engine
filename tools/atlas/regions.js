// What the land is made of and what it costs: 9 x 9 regions around the middle of the map, made one after the other.
import {signed} from './change.js';
const REGION = 128, COLUMNS = 16, AROUND = 4;
const $ = id => document.getElementById(id);
// In the order the worker says them.
const WORK = {
 time:['ms a chunk column',d=>d.getUint32(0,true)/1000/COLUMNS,2],
 filled:['chunks filled',d=>d.getUint32(4,true),0],
 columns:['chunk columns sampled',d=>d.getUint32(8,true),0],
 anchors:['columns read for features',d=>d.getUint32(12,true),0],
 caves:['cave fields',d=>d.getUint32(16,true),0],
 veins:['draws of veins',d=>d.getUint32(20,true),0]
};

// lands() gives those looked at, this one first: with two, what is told is how much more this one has.
export function makeRegions({sample, view, lands, pretty, changed, toast, ramp, ramps, list}) {
 let squares=[], side=REGION, run=0;
 const layers=land=>(land.meta.high-land.meta.low)/32;
 // The blocks of an ore in a layer of chunks of a region, for each chunk column.
 function laid(land,data,name,layer) {
  const ore=land.meta.ores.indexOf(name);
  // After the counts of the work, a number each.
  const at=Object.keys(WORK).length+ore*layers(land)+layer;
  return ore<0?0:data.getUint32(4*at,true)/COLUMNS;
 }
 function measure() {
  const key=$('measure').value, work=WORK[key];
  if(work) return {unit:work[0],read:(_,data)=>work[1](data),places:work[2]};
  return {unit:'blocks a chunk column',places:1,ore:key,read(land,data) {
   let all=0;
   for(let layer=0;layer<layers(land);layer++) all+=laid(land,data,key,layer);
   return all;
  }};
 }
 const held=()=>squares[0]?.data.length>1;
 function value(s,read) {
  const [own,other]=s.data.map((data,i)=>read(s.lands[i],data));
  return other===undefined?own:own-other;
 }
 const say=(n,places)=>held()?signed(n,places):n.toFixed(places);
 function range() {
  const {read}=measure(), all=squares.map(s=>value(s,read));
  const [low,high]=[Math.min(...all),Math.max(...all)];
  if(!held()) return [low,high];
  const most=Math.max(-low,high);
  return [-most,most];
 }
 function depths({ore}) {
  const rows=[];
  if(ore&&squares.length) {
   const land=squares[0].lands[0], {low}=land.meta;
   for(let layer=layers(land)-1;layer>=0;layer--) {
    const mean=squares.reduce((sum,s)=>sum+value(s,(land,data)=>laid(land,data,ore,layer)),0)/squares.length;
    if(mean) rows.push([low+32*layer,mean]);
   }
  }
  const most=Math.max(...rows.map(([,mean])=>Math.abs(mean)));
  $('depths').replaceChildren(...rows.map(([y,mean])=>{
   const row=document.createElement('div'), name=document.createElement('span'), bar=document.createElement('i'), n=document.createElement('b');
   name.textContent='Y '+y;n.textContent=say(mean,Math.abs(mean)<1?2:1);
   bar.style.width=Math.max(1,46*Math.abs(mean)/most)+'%';
   row.title=pretty(ore)+' from Y '+y+' to '+(y+31)+', blocks a chunk column';
   row.append(name,bar,n);
   return row;
  }));
 }
 function show() {
  const how=measure(), [low,high]=range();
  $('costramp').hidden=!squares.length;
  $('costramp').firstElementChild.style.background='linear-gradient(90deg,#'+ramps[held()?'change':'cost'].join(',#')+')';
  $('costrange').textContent=squares.length?say(low,how.places)+' – '+say(high,how.places)+' '+how.unit:'';
  const most=squares.map(s=>({s,n:value(s,how.read)})).sort((a,b)=>b.n-a.n).slice(0,3);
  list('dearest',most.map(({s,n})=>({x:s.a+side/2,z:s.b+side/2,name:say(n,how.places)})),false);
  depths(how);
  changed();
 }
 const rest=()=>{$('weigh').textContent='Measure around'};
 function stop() {run++;rest()}
 function clear() {stop();squares=[];$('costsaid').textContent='';show()}
 async function weigh() {
  clear();
  const own=++run, {x,z,unit}=view(), wanted=lands();
  // Wide enough to be told apart on the map: the region in the middle of each square stands for it.
  side=Math.max(REGION,2**Math.ceil(Math.log2(28*unit)));
  const middle=c=>Math.floor(c/side), places=[];
  for(let j=-AROUND;j<=AROUND;j++) for(let i=-AROUND;i<=AROUND;i++)
   places.push({a:(middle(x)+i)*side,b:(middle(z)+j)*side,far:Math.hypot(i,j)});
  places.sort((p,q)=>p.far-q.far);
  $('weigh').textContent='Stop';
  try {
   for(const {a,b} of places) {
    const data=[];
    for(const land of wanted) data.push(await sample(land,'region',a+side/2,b+side/2));
    if(run!==own) return;
    squares.push({a,b,data,lands:wanted});
    $('costsaid').textContent=squares.length+' / '+places.length+' regions'+(side>REGION?', one for each '+side+' blocks':'');
    show();
   }
  } catch(e) {if(run===own) toast(e.message)}
  if(run===own) rest();
 }
 $('weigh').onclick=()=>$('weigh').textContent==='Stop'?stop():weigh();
 $('unweigh').onclick=clear;
 $('measure').onchange=show;
 return {
  clear,
  // The ores of the lands looked at, each once.
  ores() {
   const names=[...new Set(lands().flatMap(land=>land.meta.ores))], chosen=$('measure').value;
   $('ores').replaceChildren(...names.map(name=>new Option(pretty(name),name)));
   if([...$('measure').options].some(o=>o.value===chosen)) $('measure').value=chosen;
   $('ores').hidden=!names.length;
  },
  draw(ctx,screen,unit) {
   const {read}=measure(), [low,high]=range();
   for(const s of squares) {
    const color=ramp(held()?'change':'cost',high>low?(value(s,read)-low)/(high-low):held()?.5:0);
    const [u,v]=screen(s.a,s.b).map(Math.round), wide=Math.round(side/unit);
    ctx.fillStyle='rgba('+color.map(Math.round)+',.72)';
    ctx.fillRect(u,v,wide-1,wide-1);
   }
  },
  at(a,b) {
   const s=squares.find(s=>a>=s.a&&a<s.a+side&&b>=s.b&&b<s.b+side), {read,places,unit}=measure();
   return s?' · '+say(value(s,read),places)+' '+unit:'';
  }
 };
}
