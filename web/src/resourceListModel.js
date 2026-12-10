export const defaultResourceList={search:'',kind:'',status:'',ownership:'',channel_id:'',sort:'recent'};

export function channelDestination(channel) {
 const cfg=channel.config||{};
 const destination=({telegram:cfg.chat_id,mattermost:cfg.target==='direct'?cfg.recipient:cfg.channel_id,matrix:cfg.room_id,smtp:cfg.to,ntfy:cfg.topic})[channel.kind];
 return destination&&destination!=='********'?String(destination):'';
}
export const isPaused=(channel,now=Date.now())=>Boolean(channel.manual_paused&&(!channel.manual_pause_until||new Date(channel.manual_pause_until).getTime()>now))||['paused','probe'].includes(channel.health?.state);
export const needsAttention=channel=>Boolean(channel.enabled&&(channel.health?.consecutive_failures>0||['paused','probe'].includes(channel.health?.state)));
export function ownership(channel,userId) {
 const owner=channel.permissions?.owner_user_id;
 return !owner?'administrator':userId&&owner===userId?'mine':'shared';
}
function channelText(channel,labels) {
 return [channel.name,channel.kind,labels[channel.kind]?.label,channelDestination(channel),channel.config?.message_thread_id].filter(value=>value&&value!=='********').join(' ');
}
function sorted(items,sort,pins=[]) {
 const pinned=new Set(pins);
 return [...items].sort((a,b)=>Number(pinned.has(b.id))-Number(pinned.has(a.id))||(sort==='name'?a.name.localeCompare(b.name):String(b.created_at||'').localeCompare(String(a.created_at||'')))||a.name.localeCompare(b.name)||a.id.localeCompare(b.id));
}
export function filterChannels(channels,settings,userId,labels={},pins=[]) {
 const query=settings.search.trim().toLocaleLowerCase();
 return sorted(channels.filter(channel=>(!query||channelText(channel,labels).toLocaleLowerCase().includes(query))&&(!settings.kind||channel.kind===settings.kind)&&(!settings.ownership||ownership(channel,userId)===settings.ownership)&&(!settings.status||(settings.status==='disabled'?!channel.enabled:settings.status==='paused'?channel.enabled&&isPaused(channel):channel.enabled&&!isPaused(channel)))),settings.sort,pins);
}
export function routeChannelIds(route) {return [...new Set([...(route.channels||[]),...(route.fallback_channel_ids||[])])];}
export function filterRoutes(routes,channels,settings,tag='',labels={},pins=[]) {
 const byId=new Map(channels.map(channel=>[channel.id,channel])),query=settings.search.trim().toLocaleLowerCase();
 return sorted(routes.filter(route=>{
  const ids=routeChannelIds(route),text=[route.name,route.slug,route.required_tag,...ids.map(id=>byId.has(id)?channelText(byId.get(id),labels):'')].join(' ').toLocaleLowerCase();
  return (!query||text.includes(query))&&(!tag||route.required_tag===tag)&&(!settings.channel_id||ids.includes(settings.channel_id))&&(!settings.status||(settings.status==='active'?route.enabled:!route.enabled));
 }),settings.sort,pins);
}
export function quickAccess(items,pins,limit=4,search='') {
 const byId=new Map(items.map(item=>[item.id,item])),selected=pins.map(id=>byId.get(id)).filter(Boolean);
 const pool=selected.length?selected:sorted(items,'recent'),query=search.trim().toLocaleLowerCase();
 const matches=pool.filter(item=>!query||[item.name,item.slug].filter(Boolean).join(' ').toLocaleLowerCase().includes(query));
 return {pinned:selected.length>0,items:matches.slice(0,limit),total:pool.length,matched:matches.length};
}
export function channelRouteCounts(routes) {
 const counts=new Map();
 for(const route of routes)for(const id of routeChannelIds(route))counts.set(id,(counts.get(id)||0)+1);
 return counts;
}
