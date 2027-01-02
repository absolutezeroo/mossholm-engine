// Where a kind of creature may live, and the places the land gives some at.
const $ = id => document.getElementById(id);
// What the worker knows of their places, by its first byte: 0 when it gives them.
const SAID = [
 '',
 'They come in water or another fluid: where depends on the world as it stands.',
 'They live under something, or in caves: not on this map.',
 'None comes with the land: they come around players, over time.',
 'No biome of this land is theirs.'
];
// More than this in view are dots.
const FEW = 60;

export function readLives(data) {
 const known=data.getUint8(0), count=data.getUint16(1,true), home=new Set(), places=[];
 for(let i=0;i<count;i++) home.add(data.getUint8(3+i));
 for(let p=3+count;p<data.byteLength;p+=8) places.push({x:data.getInt32(p,true),z:data.getInt32(p+4,true)});
 return {known,home,places};
}

// The land gives some without counting those of the region: only what died is made up for, up to that many.
function crowding(places,{most,region,least}) {
 const held=new Map();
 for(const {x,z} of places) {
  const key=Math.floor(x/region)+','+Math.floor(z/region);
  held.set(key,(held.get(key)||0)+1);
 }
 const over=[...held.values()].filter(n=>n*least>most).length;
 return 'Meant for '+most+' in a region of '+region+' blocks'+(over?': '+over+(over===1?' has':' have')+' places for more than that.':'.');
}

// sample(kind, …) and creatures() are of the land shown.
export function makeLives({sample, creatures, view, pretty, changed, marker, go}) {
 let found=null, chosen=null, run=0;
 const grouped=n=>n.toLocaleString('en');
 function clear() {
  run++;found=chosen=null;
  $('who').value='';$('livesaid').textContent='';$('nearest').hidden=true;
  changed();
 }
 async function look() {
  const name=$('who').value;
  clear();
  if(!name) return;
  const own=run, all=creatures(), which=all.findIndex(c=>c.name===name);
  $('who').value=name;$('livesaid').textContent='Looking over the whole world…';
  try {
   const data=await sample('lives',which);
   if(run!==own) return;
   found=readLives(data);chosen=all[which];
   const {known,places}=found;
   const lines=known?[SAID[known]]:[grouped(places.length)+(places.length===1?' place':' places')+' where some come with the land, if the ground there suits them.'];
   if(chosen.region) lines.push(crowding(places,chosen));
   $('livesaid').textContent=lines.join(' ');
   $('nearest').hidden=!places.length;
   changed();
  } catch(e) {if(run===own) $('livesaid').textContent=e.message}
 }
 $('who').onchange=look;
 $('nearest').onclick=()=>{
  const {x,z}=view(), far=p=>Math.hypot(p.x-x,p.z-z);
  const nearest=found.places.reduce((a,b)=>far(b)<far(a)?b:a);
  go(nearest.x,nearest.z);
 };
 return {
  clear,
  // Those of the land shown: first those meant to be alone in their region, such as a boss.
  creatures() {
   const option=({name})=>new Option(pretty(name),name), by=(a,b)=>a.name.localeCompare(b.name);
   const all=[...creatures()].sort(by), alone=all.filter(c=>c.most===1), others=all.filter(c=>c.most!==1);
   const group=(label,of)=>{
    const box=document.createElement('optgroup');
    box.label=label;box.append(...of.map(option));
    return box;
   };
   $('who').replaceChildren(new Option('None',''),
    ...[['One to a region',alone],['Others',others]].filter(([,of])=>of.length).map(([label,of])=>group(label,of)));
   $('creatures').hidden=!all.length;
  },
  // The biomes that are theirs, `null` when none of the land says anything.
  home:()=>found?.home.size?found.home:null,
  draw(ctx,screen,unit,w,h) {
   if(!found) return;
   const region=chosen.region/unit;
   if(region>=24) {
    const [u,v]=screen(0,0).map(at=>((at%region)+region)%region);
    ctx.fillStyle='#fff1cf55';
    for(let a=u;a<w;a+=region) ctx.fillRect(Math.round(a),0,1,h);
    for(let b=v;b<h;b+=region) ctx.fillRect(0,Math.round(b),w,1);
   }
   const near=found.places.filter(({x,z})=>{
    const [u,v]=screen(x,z);
    return u>=-9&&v>=-9&&u<w+9&&v<h+9;
   });
   for(const {x,z} of near) {
    if(near.length<=FEW) {marker(x,z,'#f5b8e0','');continue}
    const [u,v]=screen(x+.5,z+.5).map(Math.round);
    ctx.fillStyle='#07141b';ctx.fillRect(u-2,v-2,5,5);
    ctx.fillStyle='#f5b8e0';ctx.fillRect(u-1,v-1,3,3);
   }
  }
 };
}
