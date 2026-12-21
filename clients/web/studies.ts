import {experiment, experiment_manifest} from "../wasm/meridian_lab.js";

type Study="Rebooking"|"Upgrades"|"Pricing";
type Policy="Greedy"|"Assignment"|{Pricing:{protected_seats:number}}|{Loyalty:{tenure_weight:number}};
type Traveler={id:number; party:number; cabin:string; route:string; cohort:string};
type Manifest={study:Study; baseline:Policy; candidate:Policy; primary_outcome:string;
  hypothesis:string; metric_definitions:Record<string,string>; seeds:number[]; sensitivities:number[];
  sensitivity_unit:string; pool:{travelers:Traveler[];seat_budget:number};dataset_id:string;
  schema_version:number;population:string;fork_minute:number};
type Decision={id:number;minute:number;outcome:string;reason:string;source:string;value:number};
type Branch={metrics:Record<string,number>;decisions:Decision[]};
type Pair={seed:number;sensitivity:number;baseline:Branch;candidate:Branch};
type Metric={metric:string;baseline:number;candidate:number;difference:number;sensitivity:number;
  min:number;max:number;variance:number|null;standard_error:number|null;guardrail_passed:boolean|null};
type Report={manifest:Manifest;manifest_sha256:string;metrics:Metric[];replications:Pair[]};

const el=(id:string)=>document.getElementById(id)!;
const select=(id:string)=>el(id) as HTMLSelectElement;
function node<K extends keyof HTMLElementTagNameMap>(tag:K,text=""){
  const n=document.createElement(tag);n.textContent=text;return n;
}
function action(label:string,selected:boolean,click:()=>void){
  const b=node("button",label);b.setAttribute("aria-pressed",String(selected));b.onclick=click;return b;
}
const questions={Rebooking:"Who gets home sooner?",Upgrades:"Who gets the upgrade?",Pricing:"Should we hold seats for late demand?"};
function policy(p:Policy){
  if(p==="Greedy")return "Earliest arrival";
  if(p==="Assignment")return "Joint assignment";
  if("Loyalty" in p)return "Tenure weight ×"+p.Loyalty.tenure_weight;
  return p.Pricing.protected_seats+" seats protected";
}
const number=(x:number)=>x.toLocaleString("en-US",{maximumFractionDigits:2});
function format(key:string,x:number|null,delta=false){
  if(x===null)return "—";
  const sign=x<0?"−":delta&&x>0?"+":"";
  const n=Math.abs(x);
  if(key.endsWith("_cents"))return sign+"$"+number(n/100);
  if(key.endsWith("_minutes"))return sign+number(n)+" min";
  if(key.endsWith("_bp"))return sign+number(n/100)+(delta?" pp":"%");
  if(key.endsWith("_microdollars"))return sign+number(n/10000)+"¢";
  if(key==="spend_awarded")return sign+"$"+number(n*100);
  return sign+number(n);
}
function readReport(raw:string):Report{
  const r:Report=JSON.parse(raw), m=r.manifest;
  if(m.schema_version!==1||!Object.hasOwn(questions,m.study)||!m.seeds.length||m.seeds.length>1024||
    !m.sensitivities.includes(100)||!m.pool.travelers.length||m.pool.travelers.length>100||
    r.replications.length!==m.seeds.length*m.sensitivities.length)throw Error();
  const unique=new Set<string>();
  for(const pair of r.replications){
    if(!m.seeds.includes(pair.seed)||!m.sensitivities.includes(pair.sensitivity))throw Error();
    unique.add(pair.seed+"/"+pair.sensitivity);
    for(const b of [pair.baseline,pair.candidate]){
      if(!Array.isArray(b.decisions)||b.decisions.some(d=>!Number.isSafeInteger(d.id)||!Number.isFinite(d.value)))throw Error();
    }
  }
  if(unique.size!==r.replications.length)throw Error();
  for(const s of m.sensitivities){
    const rows=r.metrics.filter(x=>x.sensitivity===s);
    if(!rows.some(x=>x.metric===m.primary_outcome)||rows.some(x=> ![x.baseline,x.candidate,x.difference].every(Number.isFinite)))throw Error();
  }
  return r;
}
export function mountStudies(){
  let report:Report;
  let level=100,measure="",imported=false;
  const choices=Array.from(document.querySelectorAll<HTMLButtonElement>("[data-study]"));
  const filters=["route","cabin","cohort"] as const;
  const text=(id:string,value:string)=>{el(id).textContent=value;};
  function options(id:string,values:string[],all?:string){
    const items=Array.from(new Set(values)).map(v=>new Option(v,v));
    if(all)items.unshift(new Option(all,""));
    select(id).replaceChildren(...items);
  }
  function travelers(){
    const m=report.manifest;
    const pair=report.replications.find(p=>p.seed===Number(select("seed").value)&&p.sensitivity===level)!;
    const group=m.pool.travelers.filter(t=>filters.every(k=>!select(k).value||select(k).value===t[k]));
    const history=(b:Branch,t:Traveler)=>b.decisions.filter(d=>d.id===t.id);
    const delta=(t:Traveler)=>(history(pair.candidate,t).at(-1)?.value??0)-(history(pair.baseline,t).at(-1)?.value??0);
    group.sort((a,b)=>Math.abs(delta(b))-Math.abs(delta(a))||a.id-b.id);
    text("subset",group.length<3?"Fewer than three records. Group totals hidden.":group.length+" records · "+group.filter(t=>delta(t)!==0).length+" changed values. Summary above covers the full study.");
    const list=el("travelers");
    list.replaceChildren();
    text("who","No matching records");el("journey").replaceChildren();el("raw").hidden=true;
    for(const t of group){
      const party=m.study==="Rebooking"?"Party ":"Traveler ";
      const b=action(party+t.id,false,()=>{
        for(const item of list.children)item.setAttribute("aria-pressed",String(item===b));
        text("who",party+t.id+" · "+t.route+" · "+t.cohort+" · "+t.party+" in party");
        const before=history(pair.baseline,t), after=history(pair.candidate,t);
        el("journey").replaceChildren(...[before,after].map((rows,i)=>{
          const step=node("section");
          step.append(node("strong",i?"Candidate":"Baseline"));
          for(const d of rows){
            step.append(node("p",d.outcome+" · "+d.reason),node("small","Minute "+d.minute+" · "+d.source));
          }
          return step;
        }));
        el("raw").hidden=false;
        text("records",JSON.stringify({input:t,seed:pair.seed,baseline:before,candidate:after},null,2));
      });
      const diff=delta(t);
      const badge=node("small",diff===0?"Same value":m.study==="Upgrades"?(diff>0?"Gains seat":"Loses seat"):
        format(m.study==="Rebooking"?"delay_minutes":"revenue_cents",diff,true));
      if(diff&&m.study!=="Pricing")badge.className=(m.study==="Rebooking"?diff<0:diff>0)?"gain":"loss";
      b.append(badge);list.append(b);
    }
    list.querySelector("button")?.click();
  }
  function estimates(){
    const m=report.manifest;
    const rows=report.metrics.filter(r=>r.sensitivity===level);
    const row=rows.find(x=>x.metric===measure)!;
    const primary=rows.find(x=>x.metric===m.primary_outcome)!;
    const name=(key:string)=>(m.metric_definitions[key]??key).replace(" in USD cents","").replace(" in basis points","").replace("Micro USD","Cents").replace(" in hundreds of USD","");
    text("primary-name",name(primary.metric));
    el("numbers").replaceChildren(...[primary.baseline,primary.candidate,primary.difference].map((x,i)=>{
      const n=node("div");
      n.append(node("span",[policy(m.baseline),policy(m.candidate),"Absolute change"][i]),node("strong",format(primary.metric,x,i===2)));return n;
    }));
    const failures=rows.filter(x=>x.guardrail_passed===false).map(x=>name(x.metric));
    text("uncertainty","Paired change range "+format(primary.metric,primary.min,true)+" to "+format(primary.metric,primary.max,true)+" · "+
      (failures.length?"Guardrail missed · "+failures.join(", "):"Within declared guardrails"));
    text("pairs",m.seeds.length+" paired runs");
    el("measures").replaceChildren(...rows.map(r=>{
      const tr=node("tr"),cell=node("td");
      const pick=action(name(r.metric),r===row,()=>{measure=r.metric;estimates();el("measures").querySelector<HTMLButtonElement>('[aria-pressed="true"]')?.focus();});
      cell.append(pick);tr.append(cell);
      if(r.guardrail_passed===false)cell.append(node("small"," · Limit missed"));
      for(const [i,x] of [r.baseline,r.candidate,r.difference,r.standard_error].entries())tr.append(node("td",format(r.metric,x,i===2)));
      return tr;
    }));
    const plot=node("div");plot.className="spark";plot.setAttribute("aria-hidden","true");
    const diff=report.replications.filter(p=>p.sensitivity===level).map(p=>({seed:p.seed,change:p.candidate.metrics[measure]!-p.baseline.metrics[measure]!}));
    const peak=Math.max(1,...diff.map(v=>Math.abs(v.change)));
    for(const d of diff){
      const bar=node("div"),ink=node("i");
      ink.style.height=(Math.abs(d.change)/peak*50)+"%";
      if(d.change<0){ink.style.top="50%";ink.className="negative";}else ink.style.bottom="50%";
      bar.title="Seed "+d.seed+" · "+format(measure,d.change,true);
      bar.append(ink);plot.append(bar);
    }
    const more=node("details");more.append(node("summary","Paired changes by seed"),node("pre",diff.map(d=>d.seed+"    "+format(measure,d.change,true)).join("\n")));
    el("estimate").replaceChildren(node("strong",name(measure)+" · candidate minus baseline"),plot,
      node("span","Sample variance in squared source units · "+(row.variance===null?"Unavailable":number(row.variance))+". Standard errors use independent seeds. Zero spread can reflect fixed inputs."),more);
    el("sensitivity-panel").hidden=m.sensitivities.length<2;
    el("sensitivities").replaceChildren(...m.sensitivities.map(s=>{
      const r=report.metrics.find(v=>v.sensitivity===s&&v.metric===m.primary_outcome)!;
      return action(s+"% · "+format(r.metric,r.difference,true),level===s,()=>{level=s;estimates();travelers();});
    }));
  }
  function show(data:Report,batch=false){
    const m=data.manifest;
    const policies:Policy[]=m.study==="Pricing"?Array.from({length:13},(_,protected_seats)=>({Pricing:{protected_seats}})):
      m.study==="Upgrades"?[1,2,4,8,12].map(tenure_weight=>({Loyalty:{tenure_weight}})):["Greedy","Assignment"];
    report=data;imported=batch;level=100;measure=m.primary_outcome;
    for(const b of choices)b.setAttribute("aria-pressed",String(b.dataset["study"]===m.study.toLowerCase()));
    select("policy").replaceChildren(...[m.candidate,...policies.filter(p=>policy(p)!==policy(m.candidate))].map(p=>new Option(policy(p),JSON.stringify(p))));
    text("question",questions[m.study]);
    text("hypothesis","Hypothesis · "+m.hypothesis);
    text("provenance",(imported?"Imported batch":"Local WASM")+" · Simulated");
    text("limits",m.population+" · "+m.pool.seat_budget+" seats. Synthetic inputs only. No observed customer outcomes. "+m.sensitivity_unit+".");
    text("study-source",JSON.stringify({manifest_sha256:data.manifest_sha256,...m},null,2));
    text("study-error","");
    options("seed",m.seeds.map(String));
    for(const k of filters)options(k,m.pool.travelers.map(t=>t[k]),"All");
    estimates();travelers();el("report").hidden=false;
  }
  function run(id?:string){
    try{
      const m:Manifest=id?JSON.parse(experiment_manifest(id)):structuredClone(report.manifest);
      if(!id)m.candidate=JSON.parse(select("policy").value);
      if(m.seeds.length>16)throw Error("Use the batch runner for more than 16 seeds.");
      show(readReport(experiment(JSON.stringify(m))));
    }catch(e){text("study-error","Could not run this configuration. "+String(e));}
  }
  for(const b of choices)b.onclick=()=>run(b.dataset["study"]);
  el("repeat").onclick=()=>run();
  for(const k of ["seed",...filters])select(k).onchange=travelers;
  const picker=el("open-study") as HTMLInputElement;
  picker.onchange=async()=>{
    const f=picker.files?.[0];if(!f)return;
    try{
      if(f.size>32*1024*1024)throw Error();
      show(readReport(await f.text()),true);
    }catch{el("report").hidden=true;text("study-error","Choose a version 1 experiment report under 32 MiB.");}
    finally{picker.value="";}
  };
  el("export-study").onclick=()=>{
    if(!report)return;
    const a=node("a");a.href=URL.createObjectURL(new Blob([JSON.stringify(report)],{type:"application/json"}));
    a.download="meridian-"+report.manifest.study+".json";a.click();setTimeout(()=>URL.revokeObjectURL(a.href),1000);
  };
  run("rebooking");
}
