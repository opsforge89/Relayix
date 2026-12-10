import React from 'react';
import {ProviderIcon} from './integrations.jsx';

export function RecipientRules({channels,primary=[],fallback=[],rules={},onChange}) {
 const selected=[...primary,...fallback].map(id=>channels.find(channel=>channel.id===id)).filter(Boolean);
 const change=(id,field,value)=>{
  const updated={...rules,[id]:{...(rules[id]||{}),[field]:value}};
  if(!Object.values(updated[id]).some(Boolean))delete updated[id];
  onChange(updated);
 };
 return <section className="recipient-rules"><h3>Delivery conditions (optional)</h3><p className="helptext">Each selected channel can have its own conditions. Fill only the fields you need; all filled fields must match. A channel with no conditions receives every accepted event. Event type is optional.</p>{selected.map(channel=><div className="recipient-rule" key={channel.id}><div className="recipient-rule-heading"><ProviderIcon kind={channel.kind}/><strong>{channel.name}</strong>{fallback.includes(channel.id)&&<small>Fallback</small>}</div><div className="recipient-rule-fields">{[['event_type','Event type','release'],['action','Action','published'],['repository','Repository','owner/repository']].map(([field,label,placeholder])=><label key={field}>{label} (optional)<input aria-label={`${label} for ${channel.name}`} value={rules[channel.id]?.[field]||''} placeholder={placeholder} maxLength={128} onChange={event=>change(channel.id,field,event.target.value)}/></label>)}</div></div>)}{!selected.length&&<p className="helptext">Select a recipient to add conditions.</p>}</section>;
}
