"use strict";
// 两个窗口分别刷新，旧样本到达重置时间后不推算新额度。
const QuotaView=(()=>{
  const periods=["5 小时额度","每周额度"];
  const pad=n=>String(n).padStart(2,"0");
  function stamp(t) {
    const d=new Date(t);
    return `${d.getMonth()+1}/${d.getDate()} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  }
  function countdown(ms){
    const m=Math.ceil(ms/60000);
    if(m>=1440)return `${Math.floor(m/1440)} 天 ${Math.floor(m%1440/60)} 小时`;
    if(m>=60)return `${Math.floor(m/60)} 小时 ${m%60} 分`;
    return `${m} 分钟`;
  }
  function rows(samples,now=Date.now()){
    return periods.map((title,i)=>{
      const q=samples.find(x=>x.title===title);
      const valid=q&&now<(q.reset||q.valid_until||q.at+900000);
      const percent=valid?Number(q.left.toFixed(1))+"%":"—";
      const tone=!valid?"":q.left<20?"quota-low":i?"quota-week":"quota-hour";
      const change=valid&&q.change&&now-q.changed_at<3600000?
        `${q.change>0?"+":"−"}${+Math.abs(q.change).toFixed(1)} 个百分点`:"";
      const detail=q?.valid_until?(valid?"桌面版未提供重置时间":"采样已过期，等待桌面版更新"):valid&&!q.reset?"未提供重置时间":valid?`${countdown(q.reset-now)}后重置`:q?"等待重置后的新记录":"等待额度记录";
      const label=i?"每周":"5 小时";
      const hint=q?`${q.valid_until?"桌面版":""}采样 ${stamp(q.at)}${q.reset?" · 重置 "+stamp(q.reset):""}${change?" · "+stamp(q.changed_at)+" "+change:""}`:detail;
      return {label,tone,percent,detail,hint,change,fill:valid?q.left:0,at:q?.at||0};
    });
  }
  function bar(q){
    return `<div class="meter ${q.tone}"><i style="width:${q.fill}%"></i></div>`;
  }
  function full(samples){
    return rows(samples).map(q=>`<div class="quota-item" title="${q.hint}">
      <div class="quota-line"><strong>${q.label}</strong>${bar(q)}<b class="${q.tone}">${q.percent}</b></div>
      <div class="line"><small>${q.change?"最近 "+q.change:q.at?"采样 "+stamp(q.at):""}</small><small>${q.detail}</small></div>
    </div>`).join("");
  }
  function groups(k,codex,limits){
    if(k==="antigravity")return limits.agy;
    if(k==="codex"){
      const accounts=(codex||[]).filter(x=>x&&x.agent==="codex"&&Array.isArray(x.samples));
      if(accounts.length)return accounts.map(x=>({name:x.label||"默认账户",account:x.account,samples:x.samples}));
      if((codex||[]).some(x=>x&&x.title))return [{name:"默认账户",account:"default",samples:codex}];
      return [];
    }
    const samples=k==="codex"?codex:k==="claude"?limits.claude:[];
    return samples.length?[{name:"",samples}]:[];
  }
  function hint(k,limits){
    if(k==="antigravity")return limits.agy_note||"等待官方额度记录";
    if(k==="codex")return "等待 Codex 写入额度";
    if(k==="claude")return limits.linked?"等待 Claude 桌面版或终端状态栏更新":"等待 Claude 桌面版采样，终端可接入状态栏";
    if(k==="grok")return "账户额度请在 Grok 中输入 /usage 查看";
    return "本机记录未提供 5 小时和每周额度";
  }
  return {rows,bar,full,stamp,groups,hint};
})();
