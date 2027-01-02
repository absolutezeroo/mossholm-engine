// The places the whole world has few of: looked for at once, and told by what was sought.
const $ = id => document.getElementById(id);

// Lines of four, parted by tabs: what was sought, what it is, its x and its z, both empty for what is nowhere.
export function readFinds(text, pretty) {
 const groups=new Map();
 for(const line of text.split('\n').filter(Boolean)) {
  const [sought,what,x,z]=line.split('\t');
  if(!groups.has(sought)) groups.set(sought,{sought,places:[],nowhere:[]});
  const name=what.replace(/\w+:[\w/]+/g,pretty), group=groups.get(sought);
  if(x==='') group.nowhere.push(name);
  else group.places.push({name,x:+x,z:+z});
 }
 return [...groups.values()];
}

export function makeFinds({sample, pretty, list}) {
 let run=0;
 function clear() {run++;$('seek').disabled=false;$('finds').replaceChildren()}
 async function seek() {
  clear();
  const own=run;
  $('seek').disabled=true;$('finds').textContent='Searching the whole world…';
  try {
   const data=await sample('finds');
   if(run!==own) return;
   const found=readFinds(new TextDecoder().decode(data),pretty);
   $('finds').replaceChildren(...found.map(({sought,places,nowhere})=>{
    const group=document.createElement('details'), title=document.createElement('summary'), rows=document.createElement('div');
    title.textContent=sought;
    list(rows,places,false);
    for(const name of nowhere) {
     const line=document.createElement('p');
     line.textContent=name;rows.append(line);
    }
    group.append(title,rows);
    return group;
   }));
  } catch(e) {if(run===own) $('finds').textContent=e.message}
  finally {if(run===own) $('seek').disabled=false}
 }
 $('seek').onclick=seek;
 return {clear};
}
