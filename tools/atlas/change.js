// What is not the same in two lands: this one, and the other it is held against.
// The layers that are a number: where a tile holds it, and how far two lands are told apart.
export const NUMBERS = {
 height:{read:(d,p)=>d.getInt32(p+2,true),most:64,unit:' blocks',places:1},
 temp:{read:(d,p)=>d.getInt16(p+6,true)/10000,most:.5,unit:'',places:3},
 rain:{read:(d,p)=>d.getInt16(p+8,true)/10000,most:.5,unit:'',places:3},
 erosion:{read:(d,p)=>d.getInt16(p+10,true)/10000,most:.5,unit:'',places:3}
};
export const signed = (n,places) => (n>0?'+':'')+n.toFixed(places);
const SAME = [66,80,82];

// A function of a cell of both: d and e are its two tiles, p its place in them.
export function between(layer,kind,old,ramp) {
 const number=NUMBERS[layer];
 if(number) return (d,e,p)=>{
  const by=number.read(d,p)-number.read(e,p);
  return {same:!by,by,color:by?ramp('change',.5+by/number.most/2):SAME};
 };
 // The nodes of two grids have nothing to do with each other.
 if(kind.grid!==old.grid) return ()=>({same:true,color:SAME});
 return (d,e,p,x,z)=>{
  const is=kind.of(d,p,x,z), was=old.of(e,p,x,z);
  const same=kind.ids[is]===old.ids[was];
  return {same,is,was,color:same?SAME:kind.colors[is]||kind.none};
 };
}
// The lines under the map's list: each a text, its share or value, and a colour.
export function tell(layer,kind,old,cells) {
 if(kind.grid!==old.grid) return [['Other grids: not to be compared','']];
 const share=n=>(100*n/Math.max(1,cells.length)).toFixed(1)+'%', number=NUMBERS[layer];
 const moved=cells.filter(c=>!c.same), lines=[['Changed here',share(moved.length)]];
 if(number) {
  const mean=of=>of.reduce((sum,c)=>sum+c.by,0)/of.length;
  for(const [name,of,color] of [['Higher, on average',moved.filter(c=>c.by>0),[190,70,60]],['Lower, on average',moved.filter(c=>c.by<0),[70,110,180]]])
   if(of.length) lines.push([name,signed(mean(of),number.places)+number.unit+' · '+share(of.length),color]);
  return lines;
 }
 const ways=new Map();
 for(const {is,was} of moved) {
  const key=was+'>'+is;
  ways.set(key,{is,was,n:(ways.get(key)?.n||0)+1});
 }
 for(const {is,was,n} of [...ways.values()].sort((a,b)=>b.n-a.n).slice(0,12))
  lines.push([(old.names[was]||'None')+' → '+(kind.names[is]||'none'),share(n),kind.colors[is]||kind.none]);
 return lines;
}
