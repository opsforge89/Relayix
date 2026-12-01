import test from 'node:test';
import assert from 'node:assert/strict';
import {sharedChannelFields,channelChanges,routeChanges,commonValue} from '../src/bulkEditModel.js';

const fieldsFor=(kind,config)=>[
 ...(kind==='telegram'?[{key:'bot_token',label:'Bot token',secret:true},{key:'message_thread_id',label:'Topic ID',optional:true}]:[{key:'url',label:'Webhook URL',secret:true}]),
 {key:'proxy_type',label:'Connection',options:[['none','Direct'],['http','HTTP'],...(kind==='telegram'?[['mtproto','MTProto']]:[])]},
 ...(config.proxy_type==='http'?[{key:'proxy_host',label:'Proxy host'}]:[]),
];

test('mixed integration selection exposes common fields and valid connection modes only',()=>{
 const items=[{kind:'telegram',config:{}},{kind:'webhook',config:{}}];
 const fields=sharedChannelFields(items,{},fieldsFor);
 assert.deepEqual(fields.map(f=>f.key),['proxy_type']);
 assert.deepEqual(fields[0].options.map(([value])=>value),['none','http']);
 assert.deepEqual(sharedChannelFields(items,{proxy_type:'http'},fieldsFor).map(f=>f.key),['proxy_type','proxy_host']);
});

test('channel changes include checked visible fields only and never submit hidden placeholders',()=>{
 const fields=fieldsFor('telegram',{});
 assert.deepEqual(channelChanges({message_thread_id:'42'},fields),{config:{message_thread_id:'42'}});
 assert.deepEqual(channelChanges({message_thread_id:'',enabled:'false'},fields),{config:{message_thread_id:null},enabled:false});
 assert.deepEqual(channelChanges({proxy_host:'stale hidden input',enabled:'true'},fields),{enabled:true});
 assert.throws(()=>channelChanges({bot_token:'********'},fields),/new secret/);
 assert.equal(commonValue(['first','second']), '');
 assert.equal(commonValue(['same','same']), 'same');
});

test('route partial updates preserve omission and convert explicit clearing, booleans and timing values',()=>{
 assert.deepEqual(routeChanges({required_tag:'',template_id:'',enabled:'false','delivery_settings.ttl_seconds':'120','delivery_settings.quiet_enabled':'true','delivery_settings.timezone':'Europe/Moscow',channel_ids:[]}),{
  required_tag:'',template_id:null,enabled:false,channel_ids:[],delivery_settings:{ttl_seconds:120,quiet_enabled:true,timezone:'Europe/Moscow'},
 });
 assert.deepEqual(routeChanges({min_priority:'4'}),{min_priority:4});
});
