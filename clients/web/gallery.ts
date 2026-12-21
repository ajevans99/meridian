import initLab, {timeline} from "../wasm/meridian_lab.js";
import initClient from "../wasm/meridian_client.js";
import {mountBooking} from "./booking.js";

type Owner = "maya"|"leo"|"held"|"open";
type Frame = {frame: {elapsed_s:number;seat:Owner;outcome:string};why:string;trigger:string};
const el = (id:string) => document.getElementById(id)!;
const button = (id:string) => el(id) as HTMLButtonElement;
const url = new URL(location.href);
const view = url.searchParams.get("view");
const current = view === "studies" || view === "checkout" || view === "explorer" ? view : "seat";
const seatLabels = {held:"Held for Maya",open:"Available",maya:"Booked by Maya",leo:"Booked by Leo"};
const titles = new Map([["Select","Maya selects 12A"],["Pay","Maya starts checkout"],
  ["Expiry","Hold deadline"],["Reply","Bank replies"],["Compete","Leo requests 12A"]]);
const frames = (hold:number,reply:number):Frame[] => JSON.parse(timeline(hold,reply));
function scenario(){
  const hold = el("hold") as HTMLSelectElement;
  const reply = el("reply") as HTMLSelectElement;
  for (const control of [hold,reply]){
    const query = url.searchParams.get(control.id);
    if (query && Array.from(control.options).some(o=>o.value===query)) control.value=query;
  }
  const initial = Number(url.searchParams.get("frame"));
  let index = Number.isInteger(initial) && initial>=0 && initial<5 ? initial : 0;
  let timer:number|undefined;
  let story:Frame[]=[];
  const stop = () => {window.clearInterval(timer); timer=undefined; button("play").textContent="Play";};
  const link = (step:number) => "?view=seat&hold="+hold.value+"&reply="+reply.value+"&frame="+step;
  const target = document.createElement("i");
  target.textContent="12A";
  for (const row of [11,12,13]) for (const col of "ABC DEF"){
    const seat=document.createElement("i");
    seat.textContent=col===" "?String(row):"×";
    if(col===" ")seat.className="aisle";
    el("map").append(row===12 && col==="A"?target:seat);
  }
  function show(i:number) {
    const selected=story[i];
    if(!selected) return;
    index=i;
    const owner=selected.frame.seat;
    target.className="target "+owner;
    el("assignment").textContent="12A · "+seatLabels[owner];
    el("reason").textContent=selected.why;
    Array.from(el("steps").children).forEach((li,n)=>{
      const b=li.firstElementChild!;
      if(n===i)b.setAttribute("aria-current","step");else b.removeAttribute("aria-current");
    });
    button("rewind").disabled=button("back").disabled=i===0;
    button("next").disabled=i===story.length-1;
    if(button("next").disabled) stop();
    el("share").setAttribute("href",link(i));
  }
  function branch(){
    stop();
    story=frames(+hold.value,+reply.value);
    el("steps").replaceChildren(...story.map((entry,i)=>{
      const li=document.createElement("li"), b=document.createElement("button"), time=document.createElement("time");
      const t=entry.frame.elapsed_s;
      time.textContent=Math.floor(t/60)+":"+String(t%60).padStart(2,"0");
      b.append(time,titles.get(entry.trigger)??entry.trigger);
      b.onclick=()=>{stop();show(i);};
      li.append(b);
      return li;
    }));
    const baseline=frames(300,330);
    const first=story.findIndex((e,i)=>JSON.stringify(e.frame)!==JSON.stringify(baseline[i]!.frame));
    const owner=(s:Frame[])=>seatLabels[s.at(-1)!.frame.seat].toLowerCase();
    el("comparison").textContent="Baseline (5 min, 5:30) · "+owner(baseline)+". "+
      (first<0?"Same sequence.":"Branch · "+owner(story)+". First change at step "+(first+1)+".");
    el("diff").setAttribute("href",link(first<0?4:first)+"#comparison");
    show(index);
  }
  hold.onchange=reply.onchange=branch;
  button("play").onclick=()=>{
    if(timer!==undefined){stop();return;}
    if(index===story.length-1)show(0);
    button("play").textContent="Pause";
    timer=window.setInterval(()=>show(index+1),1600);
  };
  button("rewind").onclick=()=>{stop();show(0);};
  button("next").onclick=()=>{stop();show(index+1);};
  button("back").onclick=()=>{stop();show(index-1);};
  branch();
}
function explorer(){
  const picker=el("day") as HTMLInputElement;
  picker.onchange=async()=>{
    const file=picker.files?.[0];
    if(!file)return;
    el("events").replaceChildren();
    try{
      if(file.size>2000000)throw Error();
      const data=JSON.parse(await file.text());
      if(data.schema_version!==1 || !Number.isSafeInteger(data.day) || !Number.isSafeInteger(data.traveler)
          || !Array.isArray(data.events))throw Error();
      const items=data.events.map((e:Record<string,unknown>)=>{
        // Party decisions are logged once under the lead traveler.
        const shared=e["traveler"]===e["opportunity"] && e["kind"]!=="boarding" && e["kind"]!=="loyalty";
        if((e["traveler"]!==data.traveler && !shared) || e["day"]!==data.day || typeof e["kind"]!=="string" || typeof e["detail"]!=="string"
          || typeof e["cents"]!=="number" || typeof e["points"]!=="number")throw Error();
        const li=document.createElement("li"),title=document.createElement("strong"),p=document.createElement("p");
        title.textContent=String(e["seq"])+" · "+e["kind"].replaceAll("_"," ")+(e["flight"]?" · Flight "+String(e["flight"]):"");
        p.textContent=e["detail"]+(e["cents"]?" · $"+(e["cents"]/100).toFixed(2):"")+(e["points"]?" · "+e["points"]+" points":"");
        li.append(title,p);return li;
      });
      el("summary").textContent="Traveler "+String(data.traveler)+" · Day "+String(data.day+1);
      el("events").append(...items);
    }catch{el("summary").textContent="Choose a compatible version 1 traveler day.";}
  };
}
async function start(){
  await Promise.all([initLab(),initClient()]);
  el(current+"-link").setAttribute("aria-current","page");
  el(current).hidden=false;
  if(current==="checkout")await mountBooking(el("booking"));
  else if(current==="explorer") explorer();
  else if(current==="studies") (await import("./studies.js")).mountStudies();
  else scenario();
  el("loading").hidden=true;
  performance.mark("lab-ready");
}
start().catch((error:unknown)=>{
  el("loading").textContent="Unable to open the simulation. Reload or check browser storage.";
  console.error(error);
});
