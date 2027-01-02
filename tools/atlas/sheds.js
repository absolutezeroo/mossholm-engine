// The watersheds: which land drains to one place, over the whole world, and the watercourses in them.
const HALF = 32768, SEA = 2**32-1;

// As many degrees of hue from one to the next that no two near in size look alike.
function color(rank) {
 const hue=rank*137.508%360, light=.5+.07*(rank%3-1), part=.38*Math.min(light,1-light);
 return [0,8,4].map(n=>{
  const k=(n+hue/30)%12;
  return 255*(light-part*Math.max(-1,Math.min(k-3,9-k,1)));
 });
}
// The same shape as what tells biomes apart: a number for a place, and names and colours by that number.
export const noSheds = {title:'Watershed finder',all:'All watersheds',ids:[],names:[],colors:[],none:[24,52,74],of:()=>-1,rivers(){}};

export function readSheds(data) {
 const grid=data.getUint32(0,true), count=data.getUint32(4,true);
 if(!grid) return {...noSheds};
 const ends=new Uint32Array(data.buffer,8,count), side=2*HALF/grid;
 const sizes=new Map();
 for(const end of ends) if(end!==SEA) sizes.set(end,(sizes.get(end)||0)+1);
 const largest=[...sizes].sort((a,b)=>b[1]-a[1]||a[0]-b[0]);
 const ranks=new Map(largest.map(([end],rank)=>[end,rank]));
 const which=Int32Array.from(ends,end=>ranks.get(end)??-1);
 const first=8+4*count, reaches=[];
 for(let p=first;p<data.byteLength;p+=20)
  reaches.push([0,4,8,12].map(i=>data.getInt32(p+i,true)).concat(data.getFloat32(p+16,true)));
 return {
  ...noSheds,
  grid,
  // By where it ends: the same in two lands when they drain to one place.
  ids:largest.map(([end])=>'outlet '+end),
  names:largest.map(([,n],rank)=>'No. '+(rank+1)+' · '+(n*grid*grid/1e6).toFixed(1)+' km²'),
  colors:largest.map((_,rank)=>color(rank)),
  of(_d,_p,x,z) {
   const i=Math.floor((x+HALF)/grid), j=Math.floor((z+HALF)/grid);
   return i<0||j<0||i>=side||j>=side?-1:which[j*side+i];
  },
  rivers(ctx,screen,unit,w,h) {
   ctx.strokeStyle='#8fd0e8';ctx.lineCap='round';
   for(const [a,b,c,d,width] of reaches) {
    const [u,v]=screen(a,b), [s,t]=screen(c,d);
    if(Math.max(u,s)<0||Math.min(u,s)>w||Math.max(v,t)<0||Math.min(v,t)>h) continue;
    // Seen from far, the small ones would hide the land.
    if(width<unit/8) continue;
    ctx.lineWidth=Math.max(1,width/unit);
    ctx.beginPath();ctx.moveTo(u,v);ctx.lineTo(s,t);ctx.stroke();
   }
  }
 };
}
