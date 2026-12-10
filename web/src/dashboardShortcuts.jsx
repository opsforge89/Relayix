import React from 'react';
import {Plug,GitBranch,Plus,Search} from 'lucide-react';
import {ChannelActions,RouteActions,channelState} from './resourceDetails.jsx';
import {ProviderIcon,channelMethod} from './integrations.jsx';
import {RouteIcon} from './routeIcons.jsx';
import {quickAccess,routeChannelIds} from './resourceListModel.js';

function ShortcutState({state}) {
 return state.label==='Active'?<span className="shortcut-active" role="img" aria-label="Active" title="Active"/>:<span className={`status ${state.className}`}>{state.label}</span>;
}

function ChannelShortcut({channel,...props}) {
 const method=channelMethod(channel);
 return <article className="channel-card resource-row dashboard-shortcut"><ProviderIcon kind={channel.kind}/><div className="shortcut-copy"><button className="link resource-name" title={channel.name} onClick={()=>props.onView(channel)}>{channel.name}</button><span className="shortcut-description" title={method}>{method}</span></div><ShortcutState state={channelState(channel)}/><ChannelActions channel={channel} {...props}/></article>;
}

function RouteShortcut({route,channels,...props}) {
 const recipients=routeChannelIds(route).map(id=>channels.find(channel=>channel.id===id)).filter(Boolean);
 const primary=route.channels?.length||0,fallback=route.fallback_channel_ids?.length||0;
 const label=`${primary} ${primary===1?'recipient':'recipients'}${fallback?` · ${fallback} fallback`:''}`;
 const description=recipients.map(channel=>`${channel.name} · ${channelMethod(channel)}`).join('\n')||'No recipients selected';
 return <article className="route-row resource-row dashboard-shortcut"><span className="route-symbol"><RouteIcon name={route.icon} size={20}/></span><div className="shortcut-copy"><button className="link resource-name" title={route.name} onClick={()=>props.onView(route)}>{route.name}</button><div className="shortcut-meta"><button type="button" className="shortcut-recipients" aria-label={`View recipients for ${route.name}: ${description.replaceAll('\n', ', ')}`} title={description} onClick={()=>props.onView(route)}><span className="shortcut-providers" aria-hidden="true">{recipients.slice(0,4).map(channel=><span className={`shortcut-provider${route.fallback_channel_ids?.includes(channel.id)?' fallback':''}`} key={channel.id} title={`${channel.name} · ${channelMethod(channel)}`}><ProviderIcon kind={channel.kind}/></span>)}{recipients.length>4&&<span className="shortcut-provider-more">+{recipients.length-4}</span>}</span><span>{label}</span></button>{route.required_tag&&<><span className="shortcut-separator" aria-hidden="true">·</span><button type="button" className="shortcut-tag" title={route.required_tag} aria-label={`Filter tag ${route.required_tag}`} onClick={()=>props.onTag(route.required_tag)}>{route.required_tag}</button></>}</div></div><ShortcutState state={{label:route.enabled?'Active':'Disabled',className:route.enabled?'sent':'disabled'}}/><RouteActions route={route} {...props}/></article>;
}

function ShortcutPanel({type,title,access,total,query,onNavigate,onAdd,children}) {
 const channel=type==='Channels',Icon=channel?Plug:GitBranch;
 const overflow=(access.pinned||query)&&access.matched>access.items.length;
 return <section className="panel compact-panel"><div className="panel-heading"><h2><Icon size={18}/>{title}</h2><div className="actions"><button className="view-all" aria-label={`View all ${type.toLowerCase()}`} onClick={()=>onNavigate(type)}>All {total}</button><button className="icon-button" aria-label={`Add ${channel?'channel':'route'}`} onClick={onAdd}><Plus size={17}/></button></div></div><div className="compact-list">{children}</div>{!access.items.length&&<p className="empty">{query?'No matches.':`No ${type.toLowerCase()} yet.`}</p>}{overflow&&<div className="shortcut-footer"><span>{access.items.length} of {access.matched} {query?'matches':access.pinned?'pinned':''}</span><button className="link" onClick={()=>onNavigate(type)}>{access.pinned&&!query?'Manage pins':'View all'}</button></div>}</section>;
}

export function DashboardResources({channels,routes,pinnedChannels,pinnedRoutes,search,onSearch,onNavigate,onAddChannel,onAddRoute,channelProps,routeProps}) {
 const query=search.trim(),channelAccess=quickAccess(channels,pinnedChannels,4,query),routeAccess=quickAccess(routes,pinnedRoutes,4,query);
 return <><div className="dashboard-resource-tools"><h2>Quick access</h2><label className="resource-search"><Search size={16} aria-hidden="true"/><input aria-label="Search dashboard shortcuts" type="search" placeholder="Find a channel or route…" value={search} onChange={event=>onSearch(event.target.value)}/></label></div><div className="dashboard-configuration"><ShortcutPanel type="Channels" title={query?'Channels':channelAccess.pinned?'Pinned channels':'Recent channels'} access={channelAccess} total={channels.length} query={query} onNavigate={onNavigate} onAdd={onAddChannel}>{channelAccess.items.map(channel=><ChannelShortcut key={channel.id} channel={channel} {...channelProps}/>)}</ShortcutPanel><ShortcutPanel type="Routes" title={query?'Routes':routeAccess.pinned?'Pinned routes':'Recent routes'} access={routeAccess} total={routes.length} query={query} onNavigate={onNavigate} onAdd={onAddRoute}>{routeAccess.items.map(route=><RouteShortcut key={route.id} route={route} {...routeProps}/>)}</ShortcutPanel></div></>;
}
