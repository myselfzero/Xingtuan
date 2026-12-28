"use strict";
const hud=document.querySelector("#hud");
const bridge=window.__TAURI__;
const invoke=(cmd,args={})=>bridge.core.invoke(cmd,args);
const names={codex:"Codex",claude:"Claude Code",antigravity:"Antigravity",deepseek:"DeepSeek Harness",grok:"Grok"};
const shapes={
  open:"M4 10V4h6m4 0h6v6M4 14v6h6m4 0h6v-6",
  rail:"M4 4h16v16H4zM15 4v16",
  settings:"M3 7h4m4 0h10M3 17h10m4 0h4M7 7a2 2 0 1 0 4 0 2 2 0 1 0-4 0M13 17a2 2 0 1 0 4 0 2 2 0 1 0-4 0",
  hidden:"M6 6l12 12M6 18L18 6",
  float:"M14 5l-7 7 7 7",
  sync:"M20 10a8 8 0 0 0-14-4L4 9m0-5v5h5M4 14a8 8 0 0 0 14 4l2-3m0 5v-5h-5"
};
const img=k=>`<img alt="" src="avatars/${k}.png">`;
const control=(k,title)=>`<button class="icon" data-key="${k}" title="${title}" aria-label="${title}"><svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="${shapes[k]}"/></svg></button>`;
const amount=n=>n>=1e8?(n/1e8).toFixed(2)+" 亿":n>=1e4?(n/1e4).toFixed(2)+" 万":n.toLocaleString("zh-CN");
let data,limits,days=7,revision=0,selected,modelGroup="";
const sizes={small:"小",medium:"中",large:"大"};
const groups=k=>QuotaView.groups(k,data.quota_accounts?.length?data.quota_accounts:data.quotas,limits);
const current=k=>groups(k).find(g=>g.name===modelGroup)||groups(k)[0];
const rowsFor=k=>QuotaView.rows(current(k)?.samples||[]);
const reduced=matchMedia("(prefers-reduced-motion: reduce)");
const rail=()=>innerWidth<180||innerHeight<=90;
let drag=null,lastRail,menu;
function quotaBadge(q,r){
  const dash=2*Math.PI*r;
  return `<circle cx="31" cy="31" r="${r}" class="ring-base"></circle>${q.fill>0?`<circle cx="31" cy="31" r="${r}" class="${q.tone}" stroke-dasharray="${dash*q.fill/100} ${dash}"></circle>`:""}`;
}
function portrait(k,rows){
  const t=data.totals[k];
  const title=names[k]+(current(k)?.name?" · "+current(k).name:"");
  const active=data.sources.includes(k);
  const desc=t?amount(t.tokens):active?"暂无":"未接入";
  const hasQuota=rows.some(q=>q.tone);
  const label=hasQuota?rows.map(q=>q.label+" "+q.percent+" · "+q.detail).join(" / "):t?desc+" Token · "+t.calls+" 次调用":desc;
  const badge=hasQuota?`<svg class="rings" aria-hidden="true" viewBox="0 0 62 62">${quotaBadge(rows[0],29)}${quotaBadge(rows[1],24)}</svg>`:"";
  const note=hasQuota?rows.map(q=>`<span class="${q.tone}">${q.percent}</span>`).join(""):desc;
  return `<button data-key="agent:${k}" class="portrait" title="${title} · ${label}" aria-label="${title} · ${label}"><span class="face">${badge}${img(k)}</span><span class="caption">${note}</span></button>`;
}
function classic(k,rows){
  const t=data.totals[k];
  const stats=rows.some(q=>q.tone)?rows.map(q=>`<span class="edge-line" title="${q.hint}"><small>${q.label}</small><b class="${q.tone}">${q.percent}</b>${QuotaView.bar(q)}</span>`).join(""):
    `<span class="edge-line"><small>${days===1?"24 小时":days+" 天"}</small><b>${t?amount(t.tokens):"—"}</b><small>Token</small></span><span class="edge-line"><small>调用</small><b>${t?t.calls.toLocaleString("zh-CN"):"—"}</b></span>`;
  return `<button class="edge" data-key="agent:${k}" title="${names[k]} · 点击展开，拖动贴边" aria-label="展开 ${names[k]} 状态">
    ${img(k)}${stats}<span class="edge-open">展开</span></button>`;
}
function sidebar(){
  const ids=Object.keys(names).filter(id=>!data.hidden.includes(id));
  if(ids.length===1&&!data.single_ring)return classic(ids[0],rowsFor(ids[0]));
  return `<div class="edge-list"><span class="handle" title="拖动到任意屏幕边缘"></span>${ids.map(k=>portrait(k,rowsFor(k))).join("")}</div>`;
}
function statusBlock(k){
  const t=data.totals[k];
  const active=data.sources.includes(k);
  const group=current(k);
  const available=rowsFor(k).some(q=>q.tone);
  const desktop=k==="claude"&&limits.desktop;
  const sampled=available?(desktop?"桌面版 ":"采样 ")+QuotaView.stamp(Math.max(...group.samples.map(q=>q.at))):"数据设置";
  const note=k==="antigravity"&&limits.agy_note&&available?limits.agy_note:sampled;
  const title=names[k]+(available?" 剩余":"");
  const issue=!active?"未接入 · 点击数据设置选择来源":data.status.failed.includes(k)?"读取失败，请检查来源目录":
    k==="codex"&&data.legacy?"切换到 Codex 日志以显示额度":desktop?"桌面版采样已过期，等待 Claude 更新":group?"额度已过期，等待新记录":QuotaView.hint(k,limits);
  const picker=groups(k).length>1?`<div class="group tabs models">${groups(k).map((g,i)=>`<button data-key="group:${i}" aria-pressed="${g===group}">${g.name}</button>`).join("")}</div>`:"";
  return `<section class="limit-block">
    <div class="line"><div class="group">${img(k)}<h2>${title}</h2></div>
    <button class="ghost sample" data-key="settings" title="设置 ${names[k]} 数据来源">${note}</button></div>
    ${picker}
    ${available?QuotaView.full(group.samples):`<div class="agent-stats">
        <div><small>${days===1?"24 小时":days+" 天"} Token</small><b>${t?amount(t.tokens):active&&!data.status.pending&&!data.status.failed.includes(k)?"暂无记录":"—"}</b></div>
        <div><small>调用次数</small><b>${t?t.calls.toLocaleString("zh-CN"):"—"}</b></div>
      </div><small class="reason">${issue}</small>`}
    </section>`;
}
function arrive(){
  if(reduced.matches)return;
  const list=hud.querySelectorAll(".portrait,.edge,header,.limit-block,.hud-agents");
  list.forEach((el,i)=>el.animate([
    {opacity:0,transform:"scale(.65)"},
    {opacity:1,transform:"scale(1.04)",offset:.72},
    {opacity:1,transform:"scale(1)"}
  ],{duration:285,delay:i*38,fill:"backwards",easing:"ease-out"}));
}
async function dock(){
  if(!reduced.matches){
    const direction={Left:"0% 50%",Right:"100% 50%",Top:"50% 0%",Bottom:"50% 100%"};
    hud.style.transformOrigin=direction[data.edge];
    const fx=hud.animate([{opacity:1,transform:"scale(1)"},{opacity:.3,transform:"scale(.73)"}],
      {duration:160,easing:"ease-in",fill:"forwards"});
    await fx.finished;
    try{await invoke("display_hud",{mode:"rail"})}finally{fx.cancel()}
  }else await invoke("display_hud",{mode:"rail"});
}
async function expand(key){
  if(key==="sync")return update();
  if(key?.startsWith("agent:"))selected=key.slice(6);
  await invoke("display_hud",{mode:"float"});
}
function render(){
  if(!data||drag)return;
  const changed=hud.classList.contains("docked")!==rail();
  hud.classList.toggle("docked",rail());
  hud.classList.toggle("horizontal",rail()&&innerWidth>innerHeight);
  const key=document.activeElement?.dataset.key;
  if(rail()){
    const scale=innerWidth>innerHeight?innerHeight/84:innerWidth/78;
    hud.style.setProperty("--rail-scale",Math.min(1,scale));
    const content=sidebar();
    if(!changed&&content===lastRail)return;
    hud.innerHTML=content;
    lastRail=content;
  }else{
    const {totals,sources,status}=data;
    const pending=status.pending?"读取中…":status.failed.length?"检查来源":"本机用量";
    hud.innerHTML=`<header data-tauri-drag-region>
       <div class="hud-name" data-tauri-drag-region><img src="xingtuan.png" alt="">星团</div>
       <nav><button class="ghost adjust" data-key="resize" title="切换侧栏大小">侧栏 · ${sizes[data.size]}</button>${control("sync","刷新用量和额度")}${control("open","打开主面板")}${control("hidden","收回贴边侧栏")}</nav>
     </header>
     ${statusBlock(selected)}
     <div class="line hud-range"><strong>Token 用量</strong><div class="group tabs">${[1,7,30].map(d=>`<button data-key="${d}" aria-pressed="${d===days}">${d===1?"24 小时":d+" 天"}</button>`).join("")}</div></div>
     <div class="hud-agents">${Object.entries(names).map(([k,title])=>{
       const t=totals[k],active=sources.includes(k);
       const desc=t?`${t.calls.toLocaleString("zh-CN")} 次`:status.failed.includes(k)?"读取失败":active?status.pending?"读取中":"暂无记录":"未接入";
       return `<button data-key="agent:${k}" aria-pressed="${selected===k}" class="ghost hud-agent" title="${title} · ${t?t.tokens.toLocaleString("zh-CN")+" Token":desc}">${img(k)}<span>${title}</span><small>${desc}</small><b>${t?amount(t.tokens):"—"}</b></button>`;
     }).join("")}</div>
     <footer class="line"><button class="ghost" data-key="settings">数据设置</button><small>${pending}</small><button class="ghost" data-key="open">打开主面板</button></footer>`;
  }
  if(changed)arrive();
  if(key)hud.querySelector(`[data-key="${key}"]`)?.focus({preventScroll:true});
}
async function update(){
  const current=++revision;
  const [next,state]=await Promise.all([invoke("hud_data",{days}),invoke("quota_state")]);
  if(revision!==current)return;
  data=next;limits=state;
  if(!selected)selected=Object.keys(names).find(k=>!data.hidden.includes(k)&&data.sources.includes(k))||data.sources[0]||"codex";
  render();
}
function fail(){
  lastRail=undefined;
  hud.innerHTML=`<button class="ghost retry" data-key="sync">读取失败，点此重试</button>`;
}
function closeMenu(){
  menu?.remove();
  menu=null;
}
async function chooseMenu(action){
  closeMenu();
  try{
    if(action==="float"||action==="hidden")await invoke("display_hud",{mode:action});
    else if(action==="open")await invoke("open_main",{settings:true});
    else await invoke("set_rail_edge",{edge:action});
  }catch{fail()}
}
hud.addEventListener("contextmenu",e=>{
  e.preventDefault();
  closeMenu();
  menu=document.createElement("div");
  menu.className="context-menu";
  menu.innerHTML=[
    ["float","置顶悬浮窗"],["left","左侧栏"],["right","右侧栏"],["top","顶部栏"],["bottom","底部栏"],
    ["hidden","隐藏头像栏"],["open","数据设置"]
  ].map(([key,label])=>`<button type="button" data-menu="${key}">${label}</button>`).join("");
  document.body.append(menu);
  const box=menu.getBoundingClientRect();
  menu.style.left=Math.max(4,Math.min(innerWidth-box.width-4,e.clientX))+"px";
  menu.style.top=Math.max(4,Math.min(innerHeight-box.height-4,e.clientY))+"px";
  menu.querySelector("button")?.focus();
});
document.addEventListener("click",e=>{
  const button=e.target.closest("[data-menu]");
  if(button)chooseMenu(button.dataset.menu);
  else if(menu&&!e.target.closest(".context-menu"))closeMenu();
});
window.addEventListener("blur",()=>{
  closeMenu();
  if(!rail()&&!document.hidden)invoke("display_hud",{mode:"rail"}).catch(()=>{});
});

hud.addEventListener("click",async e=>{
  const k=e.target.closest("button")?.dataset.key;
  if(!k||rail())return;
  try{
    if(k==="settings"||k==="open")await invoke("open_main",{settings:k==="settings"});
    else if(k==="hidden")await dock();
    else if(k.startsWith("agent:")){
      selected=k.slice(6);render();
    }else if(k.startsWith("group:")){
      modelGroup=groups(selected)[Number(k.slice(6))].name;render();
    }else if(k==="resize"){
      const size=({small:"medium",medium:"large",large:"small"})[data.size];
      await invoke("set_size",{size});
      data.size=size;render();
    }
    else{
      if(k==="sync")await invoke("refresh");else days=Number(k);
      await update();
    }
  }catch{fail()}
});
hud.addEventListener("pointerdown",e=>{
  if(!rail()||e.button!==0||drag)return;
  e.preventDefault();
  hud.setPointerCapture(e.pointerId);
  drag={key:e.target.closest("button")?.dataset.key,id:e.pointerId,x:e.screenX,y:e.screenY,dx:Math.round(e.clientX*devicePixelRatio),dy:Math.round(e.clientY*devicePixelRatio),moved:false};
});
let frame;
hud.addEventListener("pointermove",e=>{
  if(!drag||drag.id!==e.pointerId)return;
  if(!drag.moved&&Math.hypot(e.screenX-drag.x,e.screenY-drag.y)<5)return;
  drag.moved=true;
  if(frame)return;
  frame=requestAnimationFrame(()=>{
    frame=0;
    if(drag)invoke("drag_rail",{dx:drag.dx,dy:drag.dy,finish:false}).catch(fail);
  });
});
async function release(e){
  if(!drag||e.pointerId!==drag.id)return;
  const start=drag;drag=null;
  cancelAnimationFrame(frame);frame=0;
  if(hud.hasPointerCapture(start.id))hud.releasePointerCapture(start.id);
  try{
    if(start.moved){
      await invoke("drag_rail",{dx:start.dx,dy:start.dy,finish:true});
      render();arrive();
    }
    else if(e.type==="pointerup")await expand(start.key);
  }catch{fail()}
}
for(const type of ["pointerup","pointercancel","lostpointercapture"])hud.addEventListener(type,release);
hud.addEventListener("keydown",e=>{
  if(rail()&&["Enter"," "].includes(e.key)){e.preventDefault();expand(e.target.closest("button")?.dataset.key).catch(fail)}
});
async function init(){
  const tick=()=>{if(!document.hidden)update().catch(fail)};
  await bridge.event.listen("usage-changed",tick);
  await bridge.event.listen("limits-changed",tick);
  await bridge.event.listen("rail-size",tick);
  await bridge.event.listen("hud-mode",({payload})=>{if(payload!=="hidden")update().catch(fail)});
  window.addEventListener("resize",render);
  document.addEventListener("visibilitychange",tick);
  await update();
  await invoke("ready");
  setInterval(tick,60000);
}
init().catch(fail);
