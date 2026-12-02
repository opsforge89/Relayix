import React,{useState} from 'react';
import {Pencil,CheckSquare,X} from 'lucide-react';
import {Dialog,Field,ErrorMessage} from './ui.jsx';
import {fieldsFor,integrations} from './integrations.jsx';
import {RecipientPicker} from './recipientPicker.jsx';
import {PayloadRules} from './payloadRules.jsx';
import {RouteIconPicker} from './routeIcons.jsx';
import {MAX_SELECTION,SECRET_MASK,owns,sharedChannelFields,commonValue,channelChanges,routeChanges} from './bulkEditModel.js';

export function SelectionToolbar({type,items,selected,onSelect,onEdit,onClose}) {
 const eligible=items.filter(item=>type==='channels'?item.permissions?.edit&&item.config?.body_template!==SECRET_MASK:item.can_manage!==false);
 const ids=selected.map(item=>item.id);
 return <div className="selection-toolbar" aria-label={`Selected ${type}`}><strong aria-live="polite">{ids.length} selected</strong><span className="helptext">Up to {MAX_SELECTION}</span><div className="actions"><button className="secondary compact" disabled={!eligible.length} onClick={()=>onSelect(eligible.slice(0,MAX_SELECTION).map(item=>item.id))}><CheckSquare size={15}/> Select all shown</button><button className="secondary compact" disabled={!ids.length} onClick={()=>onSelect([])}>Clear</button><button className="primary compact" disabled={!ids.length} onClick={onEdit}><Pencil size={15}/> Edit selected</button><button className="icon-button" aria-label="Finish selection" onClick={onClose}><X size={17}/></button></div></div>;
}

const booleanOptions=[['true','Enabled'],['false','Disabled']];
const routeFields=[
 {key:'enabled',label:'Enabled',options:booleanOptions},
 {key:'min_priority',label:'Minimum priority',options:[1,2,3,4,5].map(n=>[String(n),String(n)])},
 {key:'rate_limit_per_minute',label:'Rate limit per minute',type:'number',min:0,max:1000000},
 {key:'required_tag',label:'Tag',optional:true,maxLength:64},
 {key:'template_id',label:'Message template',optional:true},
 {key:'icon',label:'Icon'},
 {key:'channel_ids',label:'Recipients'},
 {key:'fallback_channel_ids',label:'Fallback recipients'},
 {key:'payload_rules',label:'Payload rules'},
 {key:'delivery_settings.ttl_seconds',label:'Message TTL (seconds)',type:'number',min:0,max:2592000,value:0},
 {key:'delivery_settings.quiet_enabled',label:'Quiet hours',options:booleanOptions,value:'false'},
 {key:'delivery_settings.timezone',label:'Timezone',value:'UTC'},
 {key:'delivery_settings.quiet_start',label:'Quiet hours start',value:'22:00',type:'time'},
 {key:'delivery_settings.quiet_end',label:'Quiet hours end',value:'08:00',type:'time'},
 {key:'delivery_settings.urgent_priority',label:'Urgent priority',options:[1,2,3,4,5].map(n=>[String(n),String(n)]),value:4},
 {key:'delivery_settings.dedup_seconds',label:'Deduplication window (seconds)',type:'number',min:0,max:300,value:0},
 {key:'delivery_settings.digest_seconds',label:'Digest window (seconds)',type:'number',min:0,max:86400,value:0},
 {key:'delivery_settings.digest_below_priority',label:'Digest below priority',options:[1,2,3,4,5].map(n=>[String(n),String(n)]),value:3},
];
const valueAt=(item,key)=>key.split('.').reduce((value,part)=>value?.[part],item);

export function BulkEditDialog({type,items,channels,templates,api,onClose,onSaved}) {
 const channel=type==='channels';
 const [values,setValues]=useState({}),[review,setReview]=useState(false),[busy,setBusy]=useState(false),[error,setError]=useState('');
 const fieldList=channel?[{key:'enabled',label:'Enabled',options:booleanOptions},...sharedChannelFields(items,values,fieldsFor)]:routeFields;
 const activeFields=fieldList.filter(field=>owns(values,field.key));
 const patch=()=>channel?channelChanges(values,fieldList):routeChanges(values);
 const initial=field=>{
  if(field.secret)return '';
  if(field.key==='channel_ids'||field.key==='fallback_channel_ids'||field.key==='payload_rules')return [];
  if(field.key==='icon')return commonValue(items.map(item=>item.icon),'git-branch');
  const common=commonValue(items.map(item=>channel&&field.key!=='enabled'?item.config?.[field.key]:valueAt(item,field.key)),field.value??field.options?.[0]?.[0]??'');
  return String(common);
 };
 const change=(key,value)=>{setValues(previous=>({...previous,[key]:value}));setError('');setReview(false)};
 const toggle=field=>{
  setValues(previous=>{const next={...previous};if(owns(next,field.key))delete next[field.key];else next[field.key]=initial(field);return next});
  setReview(false);setError('');
 };
 const save=async()=>{
  setBusy(true);setError('');
  try{const result=await api(`/api/${type}/bulk`,{method:'PATCH',body:JSON.stringify({ids:items.map(item=>item.id),changes:patch()})});onSaved(result)}
  catch(e){setError(e.message)}finally{setBusy(false)}
 };
 const renderInput=field=>{
  const value=values[field.key],set=value=>change(field.key,value);
  if(field.key==='channel_ids'||field.key==='fallback_channel_ids')return <RecipientPicker label={field.label} channels={channels} excluded={values[field.key==='channel_ids'?'fallback_channel_ids':'channel_ids']||[]} selected={value} onChange={set}/>;
  if(field.key==='payload_rules')return <PayloadRules rules={value} onChange={set}/>;
  if(field.key==='icon')return <RouteIconPicker value={value} onChange={set}/>;
  const options=field.key==='template_id'?[['','No template'],...templates.map(t=>[t.id,t.name])]:field.options;
  return <Field label={field.label} help={field.secret?'Enter the replacement value. Existing secrets stay hidden.':field.key==='required_tag'?'Leave empty to remove the tag.':undefined}>{options?<select value={value} onChange={e=>set(e.target.value)}>{options.map(([key,label])=><option key={key} value={key}>{label}</option>)}</select>:<input type={field.secret?'password':field.type||'text'} value={value} autoComplete={field.secret?'new-password':'off'} required={!field.optional} min={field.min??(field.type==='number'?1:undefined)} max={field.max??(field.type==='number'?65535:undefined)} maxLength={field.maxLength} placeholder={field.placeholder} onChange={e=>set(e.target.value)}/>}</Field>;
 };
 const reviewValue=field=>{
  const value=values[field.key];
  if(field.secret)return value?'Replace hidden value':'Clear value';
  if(field.key==='payload_rules')return `${value.length} rules`;
  if(field.key==='channel_ids'||field.key==='fallback_channel_ids')return value.length?value.map(id=>channels.find(c=>c.id===id)?.name||id).join(', '):'No recipients';
  return (field.key==='template_id'?templates.find(t=>t.id===value)?.name:field.options?.find(([key])=>key===value)?.[1])||value||'Clear value';
 };
 return <Dialog title={`Edit ${items.length} ${type}`} description="Only checked fields will change. Every selected item keeps its other settings." onClose={onClose} busy={busy} className="bulk-edit-dialog"><form onSubmit={e=>{e.preventDefault();try{patch();setReview(true);setError('')}catch(e){setError(e.message)}}}>
 <details className="bulk-selected"><summary>{items.length} selected {type}</summary><ul>{items.map(item=><li key={item.id}>{item.name}{channel?` · ${integrations[item.kind]?.label||item.kind}`:''}</li>)}</ul></details>
 {!review?<><p className="helptext">Select the fields you want to apply to every selected {channel?'channel':'route'}.</p>{channel&&<p className="helptext">Change proxy IP/host, port, connection method or credentials while keeping each channel's other settings and tokens. Changing the integration type or service destination requires re-entering hidden credentials.</p>}{fieldList.map(field=><section className={`bulk-field${owns(values,field.key)?' active':''}`} key={field.key}><label className="check"><input type="checkbox" checked={owns(values,field.key)} onChange={()=>toggle(field)}/>{`Change ${field.label}`}</label>{owns(values,field.key)&&renderInput(field)}</section>)}</>:<section className="bulk-review-section"><h3>Review changes</h3><p className="helptext">{channel?`Apply these fields to all ${items.length} channels. Unselected settings and credentials stay unchanged.`:`Apply these fields to all ${items.length} routes. Selected recipient lists and payload rules are replaced in full. Other settings, endpoint addresses and route keys stay unchanged.`}</p><dl className="bulk-review">{activeFields.map(field=><React.Fragment key={field.key}><dt>{field.label}</dt><dd>{String(reviewValue(field))}</dd></React.Fragment>)}</dl></section>}
 <ErrorMessage error={error}/><div className="form-actions">{review?<><button type="button" className="secondary" disabled={busy} onClick={()=>{setReview(false);setError('')}}>Back</button><button type="button" className="primary" disabled={busy} onClick={save}>{busy?'Saving…':`Apply to ${items.length} ${type}`}</button></>:<><button type="button" className="secondary" onClick={onClose}>Cancel</button><button type="submit" className="primary" disabled={!activeFields.length}>Review changes</button></>}</div></form></Dialog>;
}
