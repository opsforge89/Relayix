import test from 'node:test';
import assert from 'node:assert/strict';
import {telegramProxyConfig} from '../src/telegramProxy.js';

const legacy={
 bot_token:'********',chat_id:'-100123',message_thread_id:'42',custom:'keep',
 proxy_type:'mtproto',proxy_host:'proxy.example.org',proxy_port:'443',
 proxy_secret:'********',api_id:'123',api_hash:'********',chat_access_hash:'********',
 webproxy_address:'proxy.example.org',proxy_username:'********',proxy_password:'********',
};

test('switching to a new proxy removes hidden credentials without mutating the draft',()=>{
 const seed={...legacy,proxy_type:'vless',vless_url:'new-link'};
 const before={...seed};
 assert.deepEqual(telegramProxyConfig(seed),{
  bot_token:'********',chat_id:'-100123',message_thread_id:'42',custom:'keep',
  proxy_type:'vless',vless_url:'new-link',
 });
 assert.deepEqual(seed,before);
});

test('each connection keeps its active credentials and discards obsolete fields',()=>{
 for(const [mode,active] of Object.entries({
  http:['proxy_host','proxy_port','proxy_username','proxy_password'],
  mtproto:['proxy_host','proxy_port','proxy_secret','api_id','api_hash','chat_access_hash'],
  webproxy:['webproxy_address','proxy_secret','api_id','api_hash','chat_access_hash'],
  none:[],
 })) {
  const expected=Object.fromEntries(['bot_token','chat_id','message_thread_id','custom',...active].map(key=>[key,legacy[key]]));
  assert.deepEqual(telegramProxyConfig({...legacy,proxy_type:mode,vless_url:'old'}),{...expected,proxy_type:mode});
 }
});

test('legacy alias and omitted connection have canonical values',()=>{
 assert.deepEqual(telegramProxyConfig({proxy_type:'vless_xhttp',vless_url:'link',proxy_secret:'********'}),{proxy_type:'vless',vless_url:'link'});
 assert.deepEqual(telegramProxyConfig(),{proxy_type:'none'});
 assert.equal(telegramProxyConfig({proxy_type:'vless',proxy_future_setting:'keep'}).proxy_future_setting,'keep');
});
