"""Atomic configuration edits, private clones and optional attachment persistence."""
import json
import os
import subprocess
import socket
import time
import urllib.error
import urllib.request
import uuid
from runtime import credentials

BASE=os.environ['RELAYIX_TEST_BASE_URL']
suffix=uuid.uuid4().hex
channels=[];routes=[];users=[]

def request(path,data=None,method=None,session=None,headers=None):
    h={'Authorization':'Bearer '+credentials['admin_token'],'Content-Type':'application/json','X-Relay-Client':'web'}
    if session:h.update({'Authorization':'','Cookie':session})
    h.update(headers or {})
    req=urllib.request.Request(BASE+path,data=json.dumps(data).encode() if data is not None else None,method=method,headers=h)
    try:r=urllib.request.urlopen(req,timeout=20)
    except urllib.error.HTTPError as e:r=e
    with r:return r.status,json.load(r),r.headers

def ok(*args,**kwargs):
    status,value,_=request(*args,**kwargs)
    assert 200<=status<300,'Configuration API status '+str(status)+' for '+args[0]
    return value

def channel(name,kind='mattermost',config=None,session=None):
    cfg=config or {'url':'http://mock:8000','mode':'bot','bot_token':credentials['mattermost_token'],'target':'channel','channel_id':'configtools'+suffix[:10]}
    cid=ok('/api/channels',{'name':name+' '+suffix,'kind':kind,'config':cfg},session=session)['id'];channels.append(cid);return cid

def route(name,ids,session=None,**extra):
    item=ok('/api/routes',{'name':name+' '+suffix,'channel_ids':ids,**extra},session=session);routes.append(item['id']);return item

def listed(cid,session=None):return next(c for c in ok('/api/channels',session=session) if c['id']==cid)

def wait(fn,timeout=85):
    deadline=time.monotonic()+timeout
    while time.monotonic()<deadline:
        value=fn()
        if value:return value
        time.sleep(.2)
    raise AssertionError('Configuration/attachment condition timed out')

def upload(r,blob):
    boundary='configtools'+uuid.uuid4().hex
    body=(f'--{boundary}\r\nContent-Disposition: form-data; name="files"; filename="picture.png"\r\nContent-Type: image/png\r\n\r\n'.encode()+blob+f'\r\n--{boundary}--\r\n'.encode())
    req=urllib.request.Request(BASE+r['endpoint']+'/files',data=body,headers={'Content-Type':'multipart/form-data; boundary='+boundary,'X-Relay-Key':r['token']})
    try:response=urllib.request.urlopen(req,timeout=20)
    except urllib.error.HTTPError as error:response=error
    with response:return response.status,json.load(response)

def metadata(event):return ok('/api/events/'+event)['attachments'][0]
def sql(query):return subprocess.check_output(['psql','--no-psqlrc','-v','ON_ERROR_STOP=1','-Atc',query],text=True,stderr=subprocess.PIPE).strip()

original=ok('/api/attachments/settings')
try:
    source=channel('Clone source')
    old=listed(source)
    clone=ok('/api/channels/'+source+'/clone',{'name':'Channel clone '+suffix,'kind':old['kind'],'config':old['config'],'enabled':False})['id'];channels.append(clone)
    copied=listed(clone)
    assert clone!=source and copied['config']==old['config'] and not copied['manual_paused']
    assert copied['config']['bot_token']=='********'
    ok('/api/channels/'+clone+'/test',{})  # The mock requires the original real fixture token.
    redirected={**old['config'],'url':'http://mock:8000/new-target'}
    assert request('/api/channels/'+source+'/clone',{'name':'Rejected clone','kind':old['kind'],'config':redirected})[0]==400

    pair=sorted([source,clone])
    ok('/api/channels/bulk',{'ids':pair,'changes':{'enabled':True}},method='PATCH')
    uid=ok('/api/users',{'username':'config-tools-'+suffix,'display_name':'Config tools','role':'member','password':credentials['operator_password']})['id'];users.append(uid)
    status,_,headers=request('/api/auth/login',{'username':'config-tools-'+suffix,'password':credentials['operator_password']},headers={'Authorization':''})
    assert status==200
    session=headers['Set-Cookie'].split(';')[0]
    assert request('/api/attachments/settings',session=session)[0]==403
    assert request('/api/attachments/settings',{'enabled':False,'retain_history':False},method='PUT',session=session)[0]==403
    assert request('/api/channels/'+pair[0]+'/clone',{'name':'Forbidden clone','kind':old['kind'],'config':old['config']},session=session)[0]==403
    ok('/api/channels/'+pair[0]+'/access',{'owner_user_id':None,'grants':[{'user_id':uid,'can_view':True,'can_edit':True,'can_send':False}]},method='PUT')
    assert request('/api/channels/'+pair[0]+'/clone',{'name':'Edit-only clone','kind':old['kind'],'config':old['config']},session=session)[0]==403
    ok('/api/channels/'+pair[0]+'/access',{'owner_user_id':None,'grants':[{'user_id':uid,'can_view':True,'can_edit':True,'can_send':True}]},method='PUT')
    assert request('/api/channels/bulk',{'ids':pair,'changes':{'enabled':False}},method='PATCH',session=session)[0]==403
    assert all(listed(cid)['enabled'] for cid in pair)  # First permitted update must roll back.
    private=ok('/api/channels/'+pair[0]+'/clone',{'name':'Private clone '+suffix,'kind':old['kind'],'config':old['config']},session=session)['id'];channels.append(private)
    assert listed(private,session)['permissions']['owner_user_id']==uid
    assert ok('/api/channels/'+private+'/access')['grants']==[]
    assert request('/api/channels/bulk',{'ids':[source,source],'changes':{'enabled':False}},method='PATCH')[0]==400
    assert request('/api/channels/bulk',{'ids':[source],'changes':{}},method='PATCH')[0]==400

    # Changing proxy IP, port and credentials must preserve provider credentials and destinations.
    proxied=[]
    for i in range(13):
        cfg={'url':'http://mock:8000','mode':'bot','bot_token':credentials['mattermost_token'],
             'target':'channel','channel_id':'proxyrotation'+str(i)+suffix[:8],
             'proxy_type':'http','proxy_host':'proxy','proxy_port':'3129',
             'proxy_username':'old-'+uuid.uuid4().hex,'proxy_password':'old-'+uuid.uuid4().hex}
        proxied.append(channel('Proxy rotation '+str(i),config=cfg))
    before_proxy={cid:listed(cid)['config'] for cid in proxied}
    proxy_ip=socket.gethostbyname('proxy')
    ok('/api/channels/bulk',{'ids':proxied,'changes':{'config':{
        'proxy_host':proxy_ip,'proxy_port':'3128',
        'proxy_username':credentials['proxy_username'],'proxy_password':credentials['proxy_password']}}},method='PATCH')
    for cid in proxied:
        assert listed(cid)['config']=={**before_proxy[cid],'proxy_host':proxy_ip,'proxy_port':'3128'}  # Secrets stay masked.
        ok('/api/channels/'+cid+'/test',{})  # Both proxy auth and the original bot token are required.
    single=listed(proxied[0])
    single['config']['proxy_password']=credentials['proxy_password']
    ok('/api/channels/'+proxied[0],single,method='PUT')
    ok('/api/channels/'+proxied[0]+'/test',{})

    telegram=[channel('Telegram '+str(i),'telegram',{'bot_token':str(i)+':'+uuid.uuid4().hex,'chat_id':str(i+100),'message_thread_id':str(i+10)}) for i in range(2)]
    before=[listed(cid)['config'] for cid in telegram]
    ok('/api/channels/bulk',{'ids':telegram,'changes':{'config':{'message_thread_id':'42'}}},method='PATCH')
    after=[listed(cid)['config'] for cid in telegram]
    assert all(cfg['message_thread_id']=='42' for cfg in after)
    assert [cfg['chat_id'] for cfg in after]==[cfg['chat_id'] for cfg in before]
    ok('/api/channels/bulk',{'ids':telegram,'changes':{'config':{'message_thread_id':None}}},method='PATCH')
    assert all('message_thread_id' not in listed(cid)['config'] for cid in telegram)

    r1=route('Bulk route one',[source],required_tag='keep-one',delivery_settings={'ttl_seconds':600,'timezone':'Europe/Moscow'})
    r2=route('Bulk route two',[clone],required_tag='keep-two',delivery_settings={'ttl_seconds':900,'timezone':'UTC'})
    ok('/api/routes/bulk',{'ids':[r1['id'],r2['id']],'changes':{'min_priority':4,'delivery_settings':{'ttl_seconds':1200}}},method='PATCH')
    found={r['id']:r for r in ok('/api/routes')}
    for r,tag,tz,cid in [(r1,'keep-one','Europe/Moscow',source),(r2,'keep-two','UTC',clone)]:
        value=found[r['id']]
        assert value['required_tag']==tag and value['delivery_settings']['timezone']==tz
        assert value['delivery_settings']['ttl_seconds']==1200 and value['channels']==[cid]
        assert value['slug']==r['slug'] and value['min_priority']==4
    assert request('/api/routes/bulk',{'ids':[r1['id']],'changes':{'slug':'different'}},method='PATCH')[0]==400
    assert request('/api/routes/bulk',{'ids':[r1['id']],'changes':{'min_priority':None}},method='PATCH')[0]==400

    # Admission is independent of queued delivery and text webhooks.
    live=route('Attachment policy',[source])
    empty=route('Attachment sentinel',[])
    ok('/api/channels/'+source+'/pause',{})
    blob=b'picture-fixture'+os.urandom(65536)
    ok('/api/attachments/settings',{'enabled':False,'retain_history':True},method='PUT')
    assert upload(live,blob)[0]==403
    ok(live['endpoint'],{'message':'Text still accepted'},headers={'X-Relay-Key':live['token']})
    ok('/api/attachments/settings',{'enabled':True,'retain_history':False},method='PUT')
    status,pending=upload(live,blob);assert status==200
    grouped=route('Grouped attachment policy',[source],delivery_settings={'dedup_seconds':300})
    if time.time()%300>295:time.sleep(301-time.time()%300)
    status,leader=upload(grouped,blob);assert status==200
    status,follower=upload(grouped,blob);assert status==200 and follower.get('grouped')
    forbidden=channel('Attachment fallback primary',config={'url':'http://mock:8000','mode':'bot','bot_token':credentials['mattermost_token'],'target':'channel','channel_id':'forbidden'})
    fallback=route('Attachment fallback policy',[forbidden],fallback_channel_ids=[source])
    status,fallback_event=upload(fallback,blob);assert status==200
    status,sentinel=upload(empty,blob);assert status==200
    wait(lambda:not metadata(sentinel['event_id'])['available'])
    assert metadata(leader['event_id'])['available'] and metadata(follower['event_id'])['available']
    assert metadata(fallback_event['event_id'])['available']
    wait(lambda:any(d['channel_id']==source and d['status']=='queued' for d in ok('/api/deliveries?route_id='+fallback['id'])['items']))
    pending_meta=metadata(pending['event_id']);assert pending_meta['available'] and pending_meta['size']==len(blob)
    req=urllib.request.Request(BASE+'/api/events/'+pending['event_id']+'/attachments/'+pending_meta['id'],headers={'Authorization':'Bearer '+credentials['admin_token']})
    with urllib.request.urlopen(req) as response:assert response.read()==blob
    ok('/api/attachments/settings',{'enabled':False,'retain_history':False},method='PUT')
    ok('/api/channels/'+source+'/resume',{})
    deliveries=wait(lambda:[d for d in ok('/api/deliveries?route_id='+live['id'])['items'] if d['event_id']==pending['event_id'] and d['status']=='sent'])
    wait(lambda:not metadata(pending['event_id'])['available'])
    purged=metadata(pending['event_id'])
    assert purged['size']==len(blob) and purged['sha256']==pending_meta['sha256']
    assert sql("SELECT octet_length(data) FROM event_attachments WHERE id='"+purged['id']+"'")=='0'
    assert request('/api/events/'+pending['event_id']+'/attachments/'+purged['id'])[0]==410
    delivery=deliveries[0]['id']
    sql("UPDATE deliveries SET status='failed' WHERE id='"+delivery+"'")
    assert request('/api/deliveries/'+delivery+'/retry',{})[0]==409
    retry=ok('/api/deliveries/retry-batch/preview',{'filters':{'route_id':live['id'],'status':'failed'}})
    assert retry['count']==0
    try:sql("UPDATE deliveries SET status='queued' WHERE id='"+delivery+"'");raise AssertionError('Database admitted a retry after blob cleanup')
    except subprocess.CalledProcessError:pass
    print('PASS: private channel clones, atomic bulk permissions, partial route/channel changes and optional admission/history with queued-file protection and retry guards',flush=True)
finally:
    ok('/api/attachments/settings',{'enabled':original['enabled'],'retain_history':original['retain_history']},method='PUT')
    for rid in routes:request('/api/routes/'+rid,method='DELETE')
    for cid in channels:request('/api/channels/'+cid,method='DELETE')
    for uid in users:request('/api/users/'+uid,method='DELETE')
