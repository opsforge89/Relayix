import test from 'node:test';
import assert from 'node:assert/strict';
import {defaultResourceList,filterChannels,filterRoutes,quickAccess,channelRouteCounts,isPaused,needsAttention} from '../src/resourceListModel.js';

const channels=[
 {id:'one',name:'Operations',kind:'telegram',enabled:true,config:{chat_id:'-10042',message_thread_id:'123',bot_token:'hidden-token',proxy_password:'hidden-proxy'},permissions:{owner_user_id:'owner'},created_at:'2026-12-01'},
 {id:'two',name:'Finance',kind:'smtp',enabled:false,config:{to:'reports@example.test'},permissions:{owner_user_id:'other'},created_at:'2026-12-02'},
 {id:'three',name:'Monitoring',kind:'webhook',enabled:true,config:{url:'hidden-endpoint'},health:{state:'paused',consecutive_failures:3},created_at:'2026-12-03'},
];
const routes=[
 {id:'r1',name:'Daily report',slug:'daily-finance',enabled:true,channels:['two'],fallback_channel_ids:['one','two'],required_tag:'statistics',created_at:'2026-12-01'},
 {id:'r2',name:'Service monitoring',slug:'monitor',enabled:false,channels:['three'],required_tag:'support',created_at:'2026-12-02'},
];
const labels={smtp:{label:'Email (SMTP)'}};
test('channel search matches destinations, topics and labels without searching credentials',()=>{
 for(const search of ['operations','-10042','123','telegram'])assert.deepEqual(filterChannels(channels,{...defaultResourceList,search},'owner',labels).map(c=>c.id),['one']);
 assert.deepEqual(filterChannels(channels,{...defaultResourceList,search:'EMAIL'},'owner',labels).map(c=>c.id),['two']);
 for(const search of ['hidden-token','hidden-proxy','hidden-endpoint','********'])assert.equal(filterChannels(channels,{...defaultResourceList,search},'owner').length,0);
});
test('ownership, service and status filters compose and exclude paused channels from active',()=>{
 assert.deepEqual(filterChannels(channels,{...defaultResourceList,ownership:'mine',kind:'telegram',status:'active'},'owner').map(c=>c.id),['one']);
 assert.deepEqual(filterChannels(channels,{...defaultResourceList,ownership:'shared'},'owner').map(c=>c.id),['two']);
 assert.deepEqual(filterChannels(channels,{...defaultResourceList,ownership:'administrator',status:'paused'},'owner').map(c=>c.id),['three']);
 assert.equal(filterChannels(channels,{...defaultResourceList,status:'disabled'},'owner')[0].id,'two');
 assert.equal(filterChannels(channels,{...defaultResourceList,status:'active'},'owner').length,1);
});
test('route discovery includes primary and fallback channels and combines tags with status',()=>{
 assert.deepEqual(filterRoutes(routes,channels,{...defaultResourceList,search:'operations'}).map(r=>r.id),['r1']);
 assert.deepEqual(filterRoutes(routes,channels,{...defaultResourceList,channel_id:'one'},'statistics').map(r=>r.id),['r1']);
 assert.equal(filterRoutes(routes,channels,{...defaultResourceList,channel_id:'one'},'support').length,0);
 assert.equal(filterRoutes(routes,channels,{...defaultResourceList,search:'hidden-token'}).length,0);
 assert.equal(filterRoutes(routes,channels,{...defaultResourceList,status:'disabled'})[0].id,'r2');
 assert.equal(channelRouteCounts(routes).get('two'),1);
});
test('pins use only visible resources, survive unrelated filters and fall back when removed',()=>{
 const original=JSON.stringify(channels);
 assert.deepEqual(filterChannels(channels,defaultResourceList,'owner',{},['one']).map(c=>c.id),['one','three','two']);
 assert.deepEqual(quickAccess(channels,['deleted','one']).items.map(c=>c.id),['one']);
 assert.equal(quickAccess(channels,['deleted']).pinned,false);
 assert.deepEqual(quickAccess(channels,[]).items.map(c=>c.id),['three','two','one']);
 assert.deepEqual(filterChannels(channels,{...defaultResourceList,sort:'name'},'owner').map(c=>c.name),['Finance','Monitoring','Operations']);
 assert.equal(JSON.stringify(channels),original);
});
test('timed manual pauses expire and disabled or recovered channels do not trigger attention',()=>{
 assert.equal(isPaused({manual_paused:true,manual_pause_until:'2026-12-10T10:00:00Z'},Date.parse('2026-12-10T11:00:00Z')),false);
 assert.equal(isPaused({manual_paused:true}),true);
 assert.equal(needsAttention(channels[2]),true);
 assert.equal(needsAttention({...channels[2],enabled:false}),false);
 assert.equal(needsAttention({...channels[2],health:{state:'healthy',consecutive_failures:0}}),false);
});
test('dashboard stays bounded and searches beyond the displayed pin or recent window',()=>{
 const items=Array.from({length:7},(_,index)=>({id:String(index),name:`Shortcut ${index}`,slug:`route-${index}`,created_at:`2026-12-0${index+1}`}));
 const pins=items.map(item=>item.id);
 const access=quickAccess(items,pins);
 assert.equal(access.items.length,4);
 assert.equal(access.total,7);
 assert.equal(access.matched,7);
 assert.deepEqual(quickAccess(items,pins,4,'route-6').items.map(item=>item.id),['6']);
 assert.deepEqual(quickAccess(items,[],4,'Shortcut 0').items.map(item=>item.id),['0']);
 assert.equal(quickAccess(items,pins,4,'no matching shortcut').matched,0);
 assert.deepEqual(pins,['0','1','2','3','4','5','6']);
});
