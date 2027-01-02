// What the land costs to generate: 9 x 9 regions around the middle of the map, measured one after the other.
const REGION = 128, AROUND = 4;
const $ = id => document.getElementById(id);
const MEASURES = {
 time:['ms a chunk column',d=>d.getUint32(0,true)/16000],
 filled:['chunks filled',d=>d.getUint32(4,true)],
 columns:['chunk columns sampled',d=>d.getUint32(8,true)],
 anchors:['columns read for features',d=>d.getUint32(12,true)],
 caves:['cave fields',d=>d.getUint32(16,true)],
 veins:['draws of veins',d=>d.getUint32(20,true)]
};

export function makeCost({sample, view, changed, toast, ramp, list}) {
 let squares=[], side=REGION, run=0;
 const measure=()=>MEASURES[$('measure').value];
 const say=n=>n.toFixed($('measure').value==='time'?2:0);
 const range=()=>{
  const all=squares.map(s=>measure()[1](s.data));
  return [Math.min(...all),Math.max(...all)];
 };
 function show() {
  const [low,high]=range();
  $('costramp').hidden=!squares.length;
  $('costrange').textContent=squares.length?say(low)+' – '+say(high)+' '+measure()[0]:'';
  const dear=[...squares].sort((a,b)=>measure()[1](b.data)-measure()[1](a.data)).slice(0,3);
  list('dearest',dear.map(s=>({x:s.a+side/2,z:s.b+side/2,name:say(measure()[1](s.data))})),false);
  changed();
 }
 function stop() {run++;$('weigh').textContent='Measure around'}
 function clear() {stop();squares=[];$('costsaid').textContent='';show()}
 async function weigh() {
  clear();
  const own=++run, {x,z,unit}=view();
  // Wide enough to be told apart on the map: the region in the middle of each square stands for it.
  side=Math.max(REGION,2**Math.ceil(Math.log2(28*unit)));
  const middle=c=>Math.floor(c/side), places=[];
  for(let j=-AROUND;j<=AROUND;j++) for(let i=-AROUND;i<=AROUND;i++)
   places.push({a:(middle(x)+i)*side,b:(middle(z)+j)*side,far:Math.hypot(i,j)});
  places.sort((p,q)=>p.far-q.far);
  $('weigh').textContent='Stop';
  try {
   for(const {a,b} of places) {
    const data=await sample('cost',a+side/2,b+side/2);
    if(run!==own) return;
    squares.push({a,b,data});
    $('costsaid').textContent=squares.length+' / '+places.length+' regions'+(side>REGION?', one for each '+side+' blocks':'');
    show();
   }
  } catch(e) {if(run===own) toast(e.message)}
  if(run===own) stop();
 }
 const running=()=>$('weigh').textContent==='Stop';
 $('weigh').onclick=()=>running()?stop():weigh();
 $('unweigh').onclick=clear;
 $('measure').onchange=show;
 return {
  clear,
  draw(ctx,screen,unit) {
   const [low,high]=range();
   for(const s of squares) {
    const color=ramp('cost',high>low?(measure()[1](s.data)-low)/(high-low):0);
    const [u,v]=screen(s.a,s.b).map(Math.round), wide=Math.round(side/unit);
    ctx.fillStyle='rgba('+color.map(Math.round)+',.72)';
    ctx.fillRect(u,v,wide-1,wide-1);
   }
  },
  at(a,b) {
   const s=squares.find(s=>a>=s.a&&a<s.a+side&&b>=s.b&&b<s.b+side);
   return s?' · '+say(measure()[1](s.data))+' '+measure()[0]:'';
  }
 };
}
