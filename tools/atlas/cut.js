// The cut: an upright plane through the land, drawn chunk by chunk, that one drags, zooms and turns.
const SIDE = 32;
const $ = id => document.getElementById(id);

// sample(kind, ...numbers) gives a DataView, and meta() the heights, of the land looked at. changed() is called when the line on the map moves,
// go(x, z) when a place of the cut is clicked.
export function makeCut({sample, meta, pretty, changed, go, toast}) {
 const canvas=$('slice'), ctx=canvas.getContext('2d');
 const cache=new Map(), pending=new Set(), failures=new Set();
 // Where the middle of the panel is, and the pixels of a block. Plane 0 is one z, plane 1 one x.
 let at=null, plane=0, scale=2, world='', frame=0, w=0, h=0;
 const along=()=>plane?at.z:at.x, across=()=>plane?at.x:at.z;
 const place=(u,y)=>plane?[across(),y,u]:[u,y,across()];
 const block=(px,py)=>[Math.floor(along()+(px-w/2)/scale),Math.floor(at.y-(py-h/2)/scale)];

 function read(data) {
  let p=2;
  const image=document.createElement('canvas'), names=[], colors=[];
  for(let n=data.getUint16(0,true);n;n--) {
   colors.push([0,1,2].map(i=>data.getUint8(p+i)));
   const size=data.getUint16(p+3,true);
   names.push(new TextDecoder().decode(new Uint8Array(data.buffer,data.byteOffset+p+5,size)));
   p+=5+size;
  }
  image.width=image.height=SIDE;
  const c=image.getContext('2d'), pixels=c.createImageData(SIDE,SIDE);
  const thing=i=>data.getUint16(p+2*i,true);
  for(let i=0;i<SIDE*SIDE;i++) pixels.data.set([...colors[thing(i)],255],4*i);
  c.putImageData(pixels,0,0);
  return {image,name:i=>names[thing(i)]};
 }
 async function load(t) {
  pending.add(t.key);
  try {
   cache.set(t.key,read(await sample('cut',...place(t.cu*SIDE,t.cy*SIDE),plane)));
   if(cache.size>1500) cache.delete(cache.keys().next().value);
  } catch(e) {failures.add(t.key);toast(e.message)}
  finally {pending.delete(t.key);schedule()}
 }
 function draw() {
  frame=0;
  if(!at) return;
  w=canvas.width=canvas.clientWidth;h=canvas.height=canvas.clientHeight;
  ctx.imageSmoothingEnabled=false;
  const [left,top]=block(0,0), [right,bottom]=block(w,h);
  const px=u=>Math.round((u-along())*scale+w/2), py=y=>Math.round((at.y-y)*scale+h/2);
  const missing=[];
  for(let cy=Math.max(Math.floor(bottom/SIDE),meta().low/SIDE);cy<=Math.min(Math.floor(top/SIDE),meta().high/SIDE-1);cy++)
  for(let cu=Math.floor(left/SIDE);cu<=Math.floor(right/SIDE);cu++) {
   const key=[world,plane,across(),cu,cy].join(':'), tile=cache.get(key);
   if(tile) {
    cache.delete(key);cache.set(key,tile);
    ctx.drawImage(tile.image,px(cu*SIDE),py((cy+1)*SIDE),SIDE*scale,SIDE*scale);
   } else missing.push({key,cu,cy});
  }
  const far=t=>Math.hypot((t.cu+.5)*SIDE-along(),(t.cy+.5)*SIDE-at.y);
  for(const t of missing.sort((a,b)=>far(a)-far(b))) {
   if(pending.size>=3) break;
   if(!pending.has(t.key)&&!failures.has(t.key)) load(t);
  }
  ctx.font='12px "Fira Mono", monospace';
  for(let y=Math.ceil(bottom/32)*32;y<=top;y+=32) {
   if(y<meta().low||y>meta().high) continue;
   ctx.fillStyle='#fff1cf2e';ctx.fillRect(0,py(y),w,1);
   ctx.lineWidth=3;ctx.strokeStyle='#07141b';ctx.fillStyle='#fff1cf';
   ctx.strokeText('Y '+y,6,py(y)-3);ctx.fillText('Y '+y,6,py(y)-3);
  }
  // The top of the sea, and the column the cut was asked at.
  ctx.fillStyle='#a5e3d5';ctx.fillRect(0,py(meta().sea+1),w,1);
  ctx.fillStyle='#ffdd9c88';ctx.fillRect(Math.round(w/2),0,1,h);
  $('cuttitle').textContent=plane?'North – South at X '+at.x:'West – East at Z '+at.z;
  $('cutdrawn').textContent=missing.some(t=>failures.has(t.key))?'Failed · close the cut to retry':missing.length?'Cutting…':'';
 }
 function schedule() {if(!frame) frame=requestAnimationFrame(draw)}
 function moved() {schedule();changed()}
 function shift(by) {
  if(plane) at.x+=by;else at.z+=by;
  moved();
 }
 function zoom(by) {scale=Math.min(16,Math.max(1,scale*by));moved()}
 function close() {at=null;failures.clear();$('cut').hidden=true;changed()}

 $('cutclose').onclick=close;
 $('cutturn').onclick=()=>{plane=1-plane;moved()};
 $('cutback').onclick=()=>shift(-8);$('cutforth').onclick=()=>shift(8);
 $('cutout').onclick=()=>zoom(.5);$('cutin').onclick=()=>zoom(2);
 let drag;
 canvas.onpointerdown=e=>{
  if(e.button!==0) return;
  canvas.setPointerCapture(e.pointerId);
  drag={px:e.offsetX,py:e.offsetY,u:along(),y:at.y};
 };
 canvas.onpointermove=e=>{
  if(drag) {
   const u=Math.round(drag.u+(drag.px-e.offsetX)/scale);
   if(plane) at.z=u;else at.x=u;
   at.y=Math.min(meta().high,Math.max(meta().low,Math.round(drag.y+(e.offsetY-drag.py)/scale)));
   moved();
  }
  const [u,y]=block(e.offsetX,e.offsetY), cu=Math.floor(u/SIDE), cy=Math.floor(y/SIDE);
  const tile=cache.get([world,plane,across(),cu,cy].join(':'));
  const cell=(SIDE-1-(y-cy*SIDE))*SIDE+u-cu*SIDE, [x,,z]=place(u,y);
  $('cutat').textContent='X '+x+'  Y '+y+'  Z '+z+(tile?' · '+pretty(tile.name(cell)):'');
 };
 canvas.onpointerup=e=>{
  if(drag&&Math.hypot(drag.px-e.offsetX,drag.py-e.offsetY)<4) {
   const [x,,z]=place(...block(e.offsetX,e.offsetY));
   go(x,z);
  }
  drag=null;
 };
 canvas.onpointercancel=()=>{drag=null};
 canvas.onwheel=e=>{e.preventDefault();zoom(e.deltaY<0?2:.5)};
 canvas.onkeydown=e=>{
  const key={ArrowLeft:[-32,0],ArrowRight:[32,0],ArrowUp:[0,16],ArrowDown:[0,-16]}[e.key];
  if(!key) return;
  e.preventDefault();
  if(plane) at.z+=key[0];else at.x+=key[0];
  at.y=Math.min(meta().high,Math.max(meta().low,at.y+key[1]));
  moved();
 };
 return {
  open(land,x,y,z,way) {world=land;at={x,y,z};plane=way;failures.clear();$('cut').hidden=false;moved()},
  close,schedule,
  // The same plane through another land.
  see(other) {if(at) {world=other;failures.clear();moved()}},
  // What the panel shows of the plane, from above: two places of the map.
  line() {
   if(!at) return null;
   const half=canvas.clientWidth/2/scale;
   const [a,,b]=place(along()-half,0), [c,,d]=place(along()+half,0);
   return [a,b,c,d];
  }
 };
}
