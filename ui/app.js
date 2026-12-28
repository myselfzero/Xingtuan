"use strict";
const $ = selector => document.querySelector(selector);
const bridge = window.__TAURI__;
const invoke = (command, args={}) => bridge.core.invoke(command,args);
const agents = {
  codex:["Codex","选择 .codex 下的 sessions 文件夹"],
  claude:["Claude Code","选择 .claude 下的 projects 文件夹，桌面版订阅额度会自动识别"],
  antigravity:["Antigravity","选择 .gemini 可合并桌面版和 CLI，也可选择其中一个 conversations 目录"],
  deepseek:["DeepSeek Harness","选择 .dsh 下的 sessions 文件夹"],
  grok:["Grok","选择 .grok 下的 sessions 文件夹，或导入带时间戳的 xAI 用量记录"]
};
const paths = {
  home:"M3 3h7v10H3z M14 3h7v5h-7z M14 12h7v9h-7z M3 17h7v4H3z",
  sessions:"M4 4h16v13H9l-5 4z M8 9h8 M8 13h5",
  rates:"M3 12V4h9l9 9-8 8z M7.5 8a.5.5 0 1 0 1 0 .5.5 0 1 0-1 0",
  settings:"M4 6h7m4 0h5M4 18h3m4 0h9M4 12h11m4 0h1M11 6a2 2 0 1 0 4 0 2 2 0 1 0-4 0M7 18a2 2 0 1 0 4 0 2 2 0 1 0-4 0M15 12a2 2 0 1 0 4 0 2 2 0 1 0-4 0",
  compact:"M3 4h18v16H3zM12 11h6v6h-6z",
  expand:"M4 9V4h5M15 4h5v5M4 15v5h5M20 15v5h-5",
  minimize:"M5 12h14", maximize:"M5 5h14v14H5z", close:"M6 6l12 12M6 18L18 6",
  sync:"M20 10a8 8 0 0 0-14-4L4 9m0-5v5h5M4 14a8 8 0 0 0 14 4l2-3m0 5v-5h-5",
  plus:"M12 5v14M5 12h14",back:"M15 5l-7 7 7 7"
};
const icon = k => `<svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="${paths[k]}"/></svg>`;
const esc = s => String(s).replace(/[&<>"']/g,c=>({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));
const pic = k => `<img alt="" src="${k ? 'avatars/'+k : 'xingtuan'}.png">`;
const button = (act,title,inside,style="icon",attrs="") => `<button type="button" class="${style}" data-action="${esc(act)}" aria-label="${esc(title)}" title="${esc(title)}" ${attrs}>${inside}</button>`;
const pressed = on => `aria-pressed="${on}"`;
const fmt = n => Number(n).toLocaleString("zh-CN");
const short = n => n>=1e8?(n/1e8).toFixed(2)+" 亿":n>=1e4?(n/1e4).toFixed(2)+" 万":fmt(n);
const clock = n => new Date(n).toLocaleTimeString("zh-CN",{hour:"2-digit",minute:"2-digit",hour12:false});
const date = n => `${new Date(n).getMonth()+1}/${new Date(n).getDate()}`;
const timestamp = n => date(n)+" "+clock(n);
const money = (v,s) => v>0 && v<.01?"<"+s+"0.01":s+v.toFixed(2);
const accountText = a => !a||a==="default"?"默认账户":"账户 · "+String(a).slice(-8);
function estimate(t) {
  if (!t.calls) return "—";
  if (t.unknown===t.tokens) return "未定价";
  return [t.usd?money(t.usd,"$"):"",t.cny?money(t.cny,"¥"):""].filter(Boolean).join(" + ") || "0.00";
}
function rateText(v) {
  return [v.input,v.output,v.read,v.write].map(n=>(v.currency==="CNY"?"¥":"$")+n).join(" / ");
}
const modal=$("#modal"),main=$("#content");
let cfg,status,found,rates,autostart,data,view="home",filter="",days=7,offset=0,hudMode="float";
let limits,railSize="small";
let request=0,toastTimer,busy=false;
function toast(msg) {
  const t=$("#toast");
  t.hidden=false;t.textContent=msg;
  clearTimeout(toastTimer);toastTimer=setTimeout(()=>t.hidden=true,3800);
}
function controls() {
  $("#controls").innerHTML=[
    ["sync","刷新用量"],["compact","显示额度悬浮窗"],
    ["minimize","最小化"],["maximize","最大化或还原"],["close","关闭主面板，保留悬浮窗"]
  ].map(([k,title])=>button(k,title,icon(k))).join("");
}
function sidebar() {
  const nav=(k,name)=>button("nav:"+k,name,icon(k)+name,"",pressed(view===k&&(!filter||k==="sessions")));
  return nav("home","用量概览")+nav("sessions","会话记录")+
   '<div class="section">按应用查看</div>'+
   Object.keys(agents).map(a=>{
     const title=agents[a][0], t=data.totals[a];
     const desc=!cfg.sources[a]?"未接入":t?short(t.tokens)+" Token":status.pending?"读取中":"暂无用量";
     return button("agent:"+a,title+" · "+desc,pic(a)+`<div class="grow clip">${title}<small>${desc}</small></div>`,"source",pressed(filter===a));
   }).join("")+'<div class="spacer"></div>'+button("compact","显示额度悬浮窗",icon("compact")+"额度悬浮窗","show-hud")+nav("rates","模型价格")+nav("settings","数据设置");
}
function tabs(){
  return '<div class="tabs group">'+[1,7,30].map(d=>{
    const label=d===1?"24 小时":d+" 天";
    return button("days:"+d,"近 "+label,label,"",pressed(days===d));
  }).join("")+'</div>';
}
function syncStatus(){
  const problems=[...status.failed,...status.polling];
  const issue=problems.length ? " · "+[...new Set(problems)].map(a=>agents[a][0]).join("、")+" 需检查设置" : "";
  const label=status.pending?`还有 ${status.pending} 个文件待读取`:
    !Object.keys(cfg.sources).length?"尚未接入数据":status.last?"更新于 "+clock(status.last):"等待读取";
  return `<div class="status"><i class="dot ${issue?'warning':'ok'}"></i>${label}${issue}</div>`;
}
function heading(){
  const t=view==="sessions"?"会话记录":filter?agents[filter][0]:"用量概览";
  return `<div class="line"><div class="title">${filter?pic(filter):""}<h1>${t}</h1>${filter?button("all","取消筛选",view==="sessions"?agents[filter][0]+" ×":"全部应用","ghost"):""}</div>${tabs()}</div>`;
}
function empty(){
  const enabled=filter?cfg.sources[filter]:Object.keys(cfg.sources).length;
  const tip=!enabled?"接入本机日志或用量文件后，即可查看统计。":
    data.latest?"最近一次记录在 "+timestamp(data.latest)+"，已超出当前范围。":
    status.pending?"首次读取可能需要一点时间。":"请确认目录中有近 30 天的用量记录。";
  return `<section class="panel empty">${pic(filter)}<h2>${!enabled?"尚未接入":status.pending?"正在读取":"这段时间暂无用量"}</h2><p>${tip}</p>${
    enabled&&data.latest&&days<30?button("days:30","切换范围","查看近 30 天","primary"):
    button(filter?"source:"+filter:"nav:settings","选择来源","设置数据来源","primary")
  }</section>`;
}
function chart() {
  const slots=data.series, max=Math.max(1,...slots.map(t=>t.tokens));
  const step=days===1?3600000:86400000;
  const labels=slots.map((_,i)=>days===1?new Date(data.since+i*step).getHours()+"时":date(data.since+(i+1)*step-1));
  return `<section class="panel"><div class="line"><h2>用量趋势</h2><small>${days===1?"每小时":"每 24 小时"} · 峰值 ${short(max)}</small></div>
    <div class="plot">${slots.map((s,i)=>`<button class="column" data-slot="${i}" aria-label="${labels[i]}，${fmt(s.tokens)} Token"><i style="height:${100*s.tokens/max}%"></i></button>`).join("")}</div>
    <div class="axis">${labels.map((l,i)=>`<span>${i%(days===7?1:days===1?4:5)?"":l}</span>`).join("")}</div>
    ${split(data.sum)}</section>`;
}
function split(t){
  return '<div class="split">'+[["输入","input"],["输出","output"],["缓存读取","read"],["缓存写入","write"]].map(([l,k])=>`<span title="${fmt(t.usage[k])}">${l}<b>${short(t.usage[k])}</b></span>`).join("")+'</div>';
}
function quota(){
  const ids=filter?[filter]:["codex","claude","antigravity"];
  const panels=ids.filter(k=>cfg.sources[k]).flatMap(k=>{
    const groups=QuotaView.groups(k,data.quota_accounts?.length?data.quota_accounts:data.quotas,limits);
    const desc=k==="codex"&&cfg.sources[k].legacy?"切换到 Codex 会话日志以显示额度":QuotaView.hint(k,limits);
    if(!groups.length){
      if(!filter&&k!=="codex")return [];
      return [`<section class="panel"><div class="line"><h2>${agents[k][0]} 额度</h2>${button("nav:settings","数据设置","数据设置","ghost")}</div><small>${desc}</small></section>`];
    }
    return groups.map(g=>{
      const title=agents[k][0]+(g.name?" · "+g.name:"");
      const hint=k==="antigravity"?limits.agy_note||"官方命令":k==="claude"?(limits.desktop?"桌面版":"状态栏"):"本机日志";
      return `<section class="panel"><div class="line"><h2>${title} 剩余额度</h2><small>${hint}</small></div>${QuotaView.full(g.samples)}</section>`;
    });
  });
  return panels.length?`<div class="quota-grid">${panels.join("")}</div>`:"";
}
function accountTotals(){
  const rows=(data.account_totals||[]).filter(x=>!filter||x.agent===filter);
  if(rows.length<2)return "";
  return `<section class="panel account-panel"><div class="line"><h2>账号用量</h2><small>按客户端日志中的账号标识保留</small></div>
    <div class="account-grid">${rows.map(x=>`<div class="account-card"><div class="line"><strong>${esc(agents[x.agent]?.[0]||x.agent)}</strong><span>${esc(x.label||"默认账户")}</span></div><b>${short(x.total.tokens)} Token</b><small>${fmt(x.total.calls)} 次调用 · 最近 ${x.total.at?timestamp(x.total.at):"暂无记录"}</small></div>`).join("")}</div></section>`;
}
function agyQuotaControl(){
  const cli=!!limits.agy_cli,on=!!cfg.agy_enabled;
  const note=cli?(on?limits.agy_note||"已开启 · 每 5 分钟刷新，可手动刷新":"通过官方 agy 使用本机登录态查询，每 5 分钟刷新"):
    limits.agy_desktop?"已检测到桌面版，但未安装官方 agy 命令行。星团只显示本机记录":"未找到官方 agy 命令行。星团只显示本机记录";
  const label=on?(cli?"已开启":"关闭查询"):cli?"开启查询":"不可用";
  const disabled=!on&&!cli||(!cfg.sources.antigravity&&!on);
  return `<div class="row"><div class="grow">Antigravity<small>${note}</small></div>${button("agy","自动查询 Antigravity 官方额度",label,"",disabled?"disabled":pressed(on))}</div>`;
}
function detailRow(a,title,desc,t){
  return `<div class="row">${pic(a)}<div class="grow"><div class="clip" title="${esc(title)}">${esc(title)}</div><small>${esc(desc)} · ${fmt(t.calls)} 次</small></div>
    <div class="right"><b>${fmt(t.tokens)}</b><small>${estimate(t)}${t.unknown&&t.unknown!==t.tokens?" · 部分缺价":""}</small></div></div>`;
}
function overview(){
  const t=data.sum;
  const models=data.models.map(m=>detailRow(m.agent,m.model==="unknown"?"未知模型":m.model,agents[m.agent][0]+" · "+accountText(m.account)+(m.provider?" · "+m.provider:""),m.total));
  return heading()+syncStatus()+quota()+accountTotals()+(t.calls?
    `<section class="stats">
      <div class="stat"><small>Token 用量</small><b title="${fmt(t.tokens)}">${short(t.tokens)}</b><small>含缓存读写</small></div>
      <div class="stat"><small>调用次数</small><b>${fmt(t.calls)}</b><small>${fmt(data.session_count)} 个会话</small></div>
      <div class="stat"><small>预估费用</small><b class="cost">${estimate(t)}</b><small>${t.unknown?short(t.unknown)+" Token 未定价":"按 API 单价估算"}</small></div>
    </section>`+chart()+
    `<section class="panel"><div class="line"><h2>模型与渠道</h2><small>Token / 预估费用</small></div>${models.join("")}</section>`
    :empty());
}
function sessions(){
  if(!data.session_count)return heading()+empty();
  const rows=data.sessions.map(s=>detailRow(s.agent,s.models.map(m=>m==="unknown"?"未知模型":m).join(" · "),timestamp(s.total.at)+" · "+accountText(s.account)+" · "+s.id.slice(0,7),s.total));
  return heading()+`<div class="line">${syncStatus()}<small>共 ${data.session_count} 个会话 · 按最近调用排序</small></div>
   <section class="panel"><div class="line"><h2>模型与会话编号</h2><small>Token / 预估费用</small></div>${rows.join("")}</section>
   <div class="line">${button("page:prev","上一页","上一页","",offset?"":"disabled")}<small>${offset/30+1} / ${Math.ceil(data.session_count/30)}</small>${button("page:next","下一页","下一页","",offset+30>=data.session_count?"disabled":"")}</div>`;
}
function settings(){
  const first=!cfg.onboarding;
  const visible=Object.keys(agents).filter(a=>!cfg.rail_hidden.includes(a));
  const portraits=Object.keys(agents).map(a=>{
    const title=agents[a][0];
    return button("portrait:"+a,(visible.includes(a)?"从侧栏移除 ":"在侧栏显示 ")+title,pic(a)+"<span>"+(a==="deepseek"?"DeepSeek":title)+"</span>","",pressed(visible.includes(a)));
  }).join("");
  const sources=Object.keys(agents).map(a=>{
    const [title,hint]=agents[a],s=cfg.sources[a];
    let label=s?(s.legacy?"已接入旧版统计":s.path===found[a]?"默认目录":"自选路径"):(cfg.disabled.includes(a)?"已停用":found[a]?"已发现默认目录":"手动选择");
    if(status.failed.includes(a))label="无法读取，请检查路径或文件";
    else if(status.polling.includes(a))label="文件监听不可用，每 5 分钟复查";
    const info=s?s.path:found[a]||hint;
    return `<div class="row">${pic(a)}<div class="grow"><div class="clip">${title}</div>
      <small class="clip" title="${esc(info)}"><span class="${status.failed.includes(a)?"warning":s?"ok":""}">${label}</span> · ${esc(info)}</small></div>
      ${button("source:"+a,"设置 "+title,s?"管理":"接入",s?"ghost":"")}</div>`;
  }).join("");
  return `${first?`<div class="welcome">${pic("")}<div><h1>欢迎使用星团</h1><p>已自动识别本机常用目录。可更换路径或停用来源，关闭主面板后悬浮窗仍会显示。</p></div></div>`:
    '<div class="line"><h1>数据设置</h1>'+syncStatus()+'</div>'}
    <div class="line"><strong>额度悬浮窗</strong><div class="group tabs">${[["float","置顶悬浮"],["rail","贴边侧栏"],["hidden","隐藏"]].map(([id,title])=>button("hud:"+id,title,title,"",pressed(hudMode===id))).join("")}</div></div>
    <div class="line"><strong>侧栏大小</strong><div class="group tabs">${[["small","小","75%"],["medium","中","87.5%"],["large","大","100%"]].map(([k,label,pct])=>button("size:"+k,label+"号侧栏 · "+pct,label+" "+pct,"",pressed(railSize===k))).join("")}</div></div>
    <section class="rail-choice">
      <div class="line"><h2>侧栏头像</h2><small>已选 ${visible.length} 个 · 只影响贴边侧栏</small></div>
      <div class="portraits">${portraits}</div>
      <small>点头像切换显示。外圈橙色为 5 小时，内圈绿色为每周，低于 20% 变红。无额度数据时显示 Token 用量。</small>
      ${visible.length===1?'<div class="line">单头像样式<div class="group tabs">'+button("single:detail","经典数字","经典数字","",pressed(!cfg.single_ring))+button("single:ring","紧凑双环","紧凑双环","",pressed(cfg.single_ring))+'</div></div>':""}
    </section>
    <section class="panel quota-settings"><h2>订阅额度</h2>
      ${agyQuotaControl()}
      <div class="row"><div class="grow">Claude Code<small>${limits.desktop?"桌面版采样于 "+QuotaView.stamp(limits.claude[0].at)+"。":"自动读取桌面版额度。"}${limits.linked?"终端状态栏已接入。":"终端用户可选接入状态栏。"}</small></div>${button("link","管理 Claude Code 状态栏",limits.linked?"还原配置":"接入状态栏","",!cfg.sources.claude&&!limits.linked?"disabled":"")}</div>
      <small>Codex 读取会话日志。Grok 和 DeepSeek Harness 的本机用量记录未提供订阅额度。</small>
    </section>
    <section class="panel setup"><div class="line"><h2>数据来源 · ${Object.keys(cfg.sources).length} / 5</h2>${button("discover","检查常用目录，保留自选路径和已停用的来源",icon("sync")+"自动识别","ghost")}</div>${sources}</section>
    <div class="line"><small>只读原文件，保存最近 30 天的统计。可随时停用。</small>${first?button("enter","进入概览",Object.keys(cfg.sources).length?"进入概览":"稍后设置","primary"):""}</div>
    ${first?"":`<section class="panel"><div class="row"><div class="grow">开机启动<small>登录 Windows 时自动打开星团</small></div>${button("startup","开机启动",autostart?"已开启":"已关闭","",autostart===null?"disabled":pressed(autostart))}</div>
    <div class="row"><div class="grow">星团 0.5.5<small>关闭主面板保留悬浮窗，右键托盘图标可退出。</small></div>${pic("")}</div></section>`}`;
}
function pricing(){
  const dict={...rates,...cfg.rates};
  for(const m of data.models)if(m.model!=="unknown"&&!dict[m.model])dict[m.model]=null;
  return `<div class="line"><h1>模型价格</h1>${button("rate:","添加模型",icon("plus")+"添加模型","primary")}</div>
  <p class="copy">每百万 Token 的基础单价，依次为输入、输出、缓存读取、缓存写入。手动设置优先，按固定单价计算。估算费用与订阅账单可能不同。</p>
  <div class="panel">${Object.entries(dict).sort(([a],[b])=>Number(!!cfg.rates[b])-Number(!!cfg.rates[a])||a.localeCompare(b)).map(([k,v])=>
    `<div class="row"><div class="grow"><div class="clip" title="${esc(k)}">${esc(k)}</div><small>${v?(cfg.rates[k]?"手动":"内置")+" · "+rateText(v):"未定价"}</small></div>
    ${button("rate:"+k,"修改 "+k,"修改","")}</div>`).join("")}</div>`;
}
function render(){
  hideTip();
  controls();
  $("#sidebar").innerHTML=sidebar();
  const top=main.scrollTop;
  main.innerHTML=({home:overview,sessions,settings,rates:pricing})[view]();
  main.scrollTop=top;
}
async function update(){
  const seq=++request;
  const [next,state]=await Promise.all([invoke("snapshot",{days,filter,offset}),invoke("quota_state")]);
  if(seq!==request)return;
  if(offset&&offset>=next.session_count){offset=0;return update()}
  data=next;limits=state; render();
}
function navigate(page,a=""){
  view=page;filter=a;offset=0;main.scrollTop=0;return update();
}
async function save(next){
  await invoke("configure",{cfg:next});cfg=next;
  modal.close();
}
function dialog(title,body){
  modal.innerHTML=`<div class="line"><h2 id="dialog-heading">${esc(title)}</h2>${button("cancel","关闭",icon("close"))}</div>${body}`;
  modal.setAttribute("aria-labelledby","dialog-heading");
  if (!modal.open)modal.showModal();
}
function sourceDialog(a){
  const s=cfg.sources[a];
  const hint=agents[a][1];
  const entry=(kind,label,description)=>button(kind+":"+a,label,`<div class="grow">${label}<small>${esc(description)}</small></div>`,"");
  const current=s?`<p class="copy">当前来源 · ${esc(s.path)}</p>`:"";
  dialog(agents[a][0],`<p class="copy">${hint}。请选择专用文件夹或文件，不要选择整个磁盘。仅在本机提取模型、用量和时间，会话编号以摘要保存。</p>
    ${current}<div class="stack">
    ${found[a]?entry("default","使用默认目录",found[a]):""}
    ${entry("folder","选择其他文件夹","支持其他盘符，包含子文件夹")}
    ${entry("file","选择单个文件",a==="antigravity"?"单个会话 .db 或 JSON 用量记录":a==="deepseek"?"JSONL 或 Zstandard 压缩日志":a==="claude"?"JSONL 会话记录或仅含额度的 plan-usage-history.json":a==="codex"?"JSONL 会话记录":"JSON 数组、单条记录或 JSONL")}
    ${found.legacy?entry("legacy","使用旧版用量库","只读取此应用的历史统计，不与其他目录叠加"):""}
    ${s?button("remove:"+a,"停用来源","停用此来源","danger ghost"):""}</div>`);
}
let pending;
async function choose(a,src){
  if(cfg.sources[a] && (cfg.sources[a].path!==src?.path||cfg.sources[a].legacy!==src?.legacy)){
    pending={a,src};
    dialog(src?"更换来源":"停用来源",`<p class="copy">这会清除星团内 ${agents[a][0]} 的用量缓存，保留原始文件。${src?"将从新来源重新统计。":""}</p><div class="line">${button("cancel","取消","取消","ghost")}${button("confirm","确认","确认","primary")}</div>`);
    return;
  }
  await applySource(a,src);
}
async function applySource(a,src){
  const next=structuredClone(cfg);
  next.disabled=next.disabled.filter(id=>id!==a);
  if(src)next.sources[a]=src;else {delete next.sources[a];next.disabled.push(a);if(a==="antigravity")next.agy_enabled=false}
  await save(next);
  if(!src && filter===a)filter="";
  await update();
}
function rateDialog(k){
  const v=cfg.rates[k]||rates[k]||{};
  const fields=[["input","输入"],["output","输出"],["read","缓存读取"],["write","缓存写入"]].map(([id,label])=>
    `<label>${label}<input name="${id}" type="number" required min="0" max="1000000" step="any" value="${v[id]??""}"></label>`).join("");
  dialog(k?"修改模型单价":"添加模型价格",`<form id="rate"><label>模型名称<input name="model" required maxlength="84" value="${esc(k)}" ${k?"readonly":""}></label>
    <label>每百万 Token<select name="currency"><option value="USD">美元</option><option value="CNY" ${v.currency==="CNY"?"selected":""}>人民币</option></select></label>
    <div class="rate-grid">${fields}</div><div class="line">${cfg.rates[k]?button("reset:"+k,"恢复默认",rates[k]?"恢复默认":"移除自定价","ghost"):"<small>覆盖该模型的默认计价规则</small>"}<button class="primary">保存</button></div></form>`);
}
function formError(message){
  const form=$("#rate");
  if(!form.querySelector(".danger.message"))form.insertAdjacentHTML("beforeend",'<p class="danger message" role="alert"></p>');
  form.querySelector(".danger.message").textContent=message;
}
modal.addEventListener("submit",async event=>{
  event.preventDefault();if(busy)return;
  const form=Object.fromEntries(new FormData(event.target));
  const k=form.model.trim().toLowerCase();
  if(!/^[a-z0-9][a-z0-9_.:/-]*$/.test(k)||k==="unknown"||k==="constructor"||k.startsWith("sk-")){
    formError("请填写有效的模型 ID");return;
  }
  const r={currency:form.currency};
  for(const field of ["input","output","read","write"])r[field]=Number(form[field]);
  busy=true;
  try{
    await save({...cfg,rates:{...cfg.rates,[k]:r}});await update();
  }catch(e){formError(String(e))}
  finally{busy=false}
});
async function action(key){
  const [act,...rest]=key.split(":"),a=rest.join(":");
  if(["maximize","minimize","close"].includes(act)){
    const win=bridge.window.getCurrentWindow();return win[act==="maximize"?"toggleMaximize":act]();
  }
  if(act==="cancel"){modal.close();return}
  if(act==="sync"){await invoke("refresh");return update()}
  if(act==="compact"||act==="hud"){
    await invoke("display_hud",{mode:a||"float"});
    return;
  }
  if(act==="size"){
    await invoke("set_size",{size:a});railSize=a;render();return;
  }
  if(act==="agy"){
    await save({...cfg,agy_enabled:!cfg.agy_enabled});return update();
  }
  if(act==="link"){
    const action=limits.linked?"还原状态栏":"接入星团状态栏";
    const tip=limits.linked?"恢复接入时备份的状态栏。若原程序已卸载，原状态栏可能无法显示。":"星团会备份并替换 Claude Code 的 statusLine。仅在本机保存订阅额度与时间，不转发输入。接入后重启 Claude Code，在下一次正常使用时等待更新。";
    return dialog(action,`<p class="copy">${tip}</p><div class="line">${button("cancel","取消","取消","ghost")}${button("confirm-link",action,action,"primary")}</div>`);
  }
  if(act==="confirm-link"){
    await invoke("claude_link",{enable:!limits.linked});
    modal.close();await update();toast("状态栏配置已更新，请重新打开 Claude Code");return;
  }
  if(act==="portrait"){
    const hidden=new Set(cfg.rail_hidden);
    if(!hidden.delete(a))hidden.add(a);
    if(hidden.size===Object.keys(agents).length){toast("请至少保留一个头像");return}
    await save({...cfg,rail_hidden:[...hidden]});return update();
  }
  if(act==="single"){await save({...cfg,single_ring:a==="ring"});return update()}
  if(act==="discover"){
    found=await invoke("discover");
    const next=structuredClone(cfg);
    let count=0;
    for(const id of Object.keys(agents)){
      if(found[id]&&!next.sources[id]&&!next.disabled.includes(id)){
        next.sources[id]={path:found[id],legacy:false};count++;
      }
    }
    if(count)await save(next);
    await update();
    toast(count?"已自动接入 "+count+" 个来源":"已检查默认目录，保留自选和已停用的来源");
    return;
  }
  if(act==="nav"){
    if(!cfg.onboarding&&a!=="settings")await save({...cfg,onboarding:true});
    return navigate(a,a==="sessions"?filter:"");
  }
  if(act==="all")return navigate(view);
  if(act==="agent"){
    if(!cfg.sources[a])return sourceDialog(a);
    if(!cfg.onboarding)await save({...cfg,onboarding:true});
    return navigate(view==="sessions"?"sessions":"home",filter===a?"":a);
  }
  if(act==="days"){days=Number(a);offset=0;return update()}
  if(act==="page"){offset+=a==="next"?30:-30;main.scrollTop=0;return update()}
  if(act==="enter"){await save({...cfg,onboarding:true});return navigate("home")}
  if(act==="source")return sourceDialog(a);
  if(act==="default"||act==="legacy")return choose(a,{path:found[act==="legacy"?"legacy":a],legacy:act==="legacy"});
  if(act==="folder"||act==="file"){
    const path=await invoke("select_path",{file:act==="file"});
    if(path)await choose(a,{path,legacy:false});
    return;
  }
  if(act==="confirm")return applySource(pending.a,pending.src);
  if(act==="remove")return choose(a,null);
  if(act==="rate")return rateDialog(a);
  if(act==="reset"){
    const next=structuredClone(cfg);delete next.rates[a];await save(next);return update();
  }
  if(act==="startup"){await invoke("startup",{enable:!autostart});autostart=!autostart;render()}
}
document.addEventListener("click",async e=>{
  const b=e.target.closest("button[data-action]");
  if(!b || busy)return;
  const locked=modal.open||/^(portrait|single|size):/.test(b.dataset.action)||["enter","startup","compact","discover","agy"].includes(b.dataset.action);
  if(locked){busy=true;b.setAttribute("aria-busy","true")}
  try{await action(b.dataset.action)}
  catch(e){if(modal.open)modal.close();toast(String(e))}
  finally{if(locked){b.removeAttribute("aria-busy");busy=false}}
});
function hideTip(){$(".tip")?.remove()}
function showTip(e){
  const col=e.target.closest("[data-slot]");
  if(!col)return;
  hideTip();
  const index=Number(col.dataset.slot),t=data.series[index];
  const step=days===1?3600000:86400000,start=data.since+index*step;
  const box=col.getBoundingClientRect();
  const tip=document.createElement("div");tip.className="tip";
  tip.innerHTML=`<small>${timestamp(start)} – ${timestamp(start+step)}</small><b>${fmt(t.tokens)} Token</b><small>${t.calls} 次调用 · ${estimate(t)}</small>`;
  document.body.append(tip);
  tip.style.left=Math.max(12,Math.min(innerWidth-tip.offsetWidth-12,box.x+box.width/2-tip.offsetWidth/2))+"px";
  tip.style.top=Math.max(10,box.y-tip.offsetHeight-5)+"px";
}
for(const ev of ["pointerover","focusin"])main.addEventListener(ev,showTip);
for(const ev of ["pointerout","focusout","scroll"])main.addEventListener(ev,hideTip);
window.addEventListener("resize",hideTip);
async function init(){
  if(!bridge)throw new Error("请通过星团桌面程序打开此界面");
  await bridge.event.listen("usage-changed",({payload})=>{
    status=payload;
    if(cfg&&!document.hidden)update().catch(toast);
  });
  const initial=await invoke("init_state");
  ({settings:cfg,status,found,rates,autostart,hud:hudMode,size:railSize}=initial);
  view=cfg.onboarding&&!window.openSettings?"home":"settings";
  await bridge.event.listen("rail-size",({payload})=>{railSize=payload;if(view==="settings"&&data)render()});
  await bridge.event.listen("limits-changed",()=>{if(!document.hidden)update().catch(toast)});
  await bridge.event.listen("open-settings",()=>navigate("settings").catch(toast));
  await bridge.event.listen("hud-mode",({payload})=>{
    hudMode=payload;
    if(view==="settings"&&data)render();
  });
  await update();await invoke("ready");
  const tick=()=>{if(!document.hidden)update().catch(toast)};
  setInterval(tick,60000);
  document.addEventListener("visibilitychange",tick);
}
init().catch(e=>{controls();main.textContent="星团 · "+(e.message||String(e))});
