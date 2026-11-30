const connectionFields={
 http:['proxy_host','proxy_port','proxy_username','proxy_password'],
 mtproto:['proxy_host','proxy_port','proxy_secret','api_id','api_hash','chat_access_hash'],
 webproxy:['webproxy_address','proxy_secret','api_id','api_hash','chat_access_hash'],
 vless:['vless_url'],
};
const proxyFields=[...new Set(Object.values(connectionFields).flat())];

export function telegramProxyConfig(config={}) {
 const mode=config.proxy_type==='vless_xhttp'?'vless':config.proxy_type||'none';
 const result={...config,proxy_type:mode};
 const active=new Set(connectionFields[mode]||[]);
 for(const field of proxyFields)if(!active.has(field))delete result[field];
 return result;
}
