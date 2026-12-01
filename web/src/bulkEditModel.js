export const MAX_SELECTION=100;
export const SECRET_MASK='********';
export const owns=(value,key)=>Object.prototype.hasOwnProperty.call(value,key);

export function sharedChannelFields(items,changes,fieldsFor) {
 if(!items.length)return [];
 const lists=items.map(item=>fieldsFor(item.kind,{...item.config,...changes}));
 return lists[0].filter(field=>lists.every(list=>list.some(other=>other.key===field.key))).map(field=>{
  const matches=lists.map(list=>list.find(other=>other.key===field.key));
  return {...field,label:matches.every(other=>other.label===field.label)?field.label:field.key==='url'?'Destination URL':field.label,
   optional:matches.every(other=>other.optional),
   options:field.options?.filter(([value])=>matches.every(other=>other.options?.some(([option])=>option===value)))};
 });
}

export function commonValue(values,fallback='') {
 return values.length&&values.every(value=>JSON.stringify(value)===JSON.stringify(values[0]))?values[0]??fallback:fallback;
}

export function channelChanges(values,fields) {
 const config={};
 for(const field of fields)if(owns(values,field.key)){
  const value=values[field.key];
  if(value===SECRET_MASK&&field.secret)throw new Error('Enter a new secret value. Hidden placeholders cannot be applied.');
  config[field.key]=value===''&&field.optional?null:value;
 }
 return {...(Object.keys(config).length?{config}:{}),...(owns(values,'enabled')?{enabled:values.enabled==='true'}:{})};
}

export function routeChanges(values) {
 const changes={},settings={};
 for(const [key,value] of Object.entries(values)){
  if(key.startsWith('delivery_settings.')){
   const name=key.slice('delivery_settings.'.length);
   settings[name]=['quiet_enabled'].includes(name)?value==='true':['timezone','quiet_start','quiet_end'].includes(name)?value:Number(value);
  }else if(key==='enabled')changes[key]=value==='true';
  else if(['min_priority','rate_limit_per_minute'].includes(key))changes[key]=Number(value);
  else changes[key]=key==='template_id'?(value||null):value;
 }
 if(Object.keys(settings).length)changes.delivery_settings=settings;
 return changes;
}
