"""Channel/route cloning, explicit bulk review, mobile selection and attachment controls."""
import os
import socket
import uuid
from playwright.sync_api import sync_playwright,expect
from runtime import credentials

BASE=os.environ['RELAYIX_TEST_BASE_URL']
with sync_playwright() as p:
    browser=p.chromium.launch()
    page=browser.new_page(viewport={'width':1440,'height':1000})
    page.set_default_timeout(15000)
    errors=[];page.on('pageerror',lambda error:errors.append(str(error)))
    api=p.request.new_context(base_url=BASE,extra_http_headers={'Authorization':'Bearer '+credentials['admin_token'],'X-Relay-Client':'web'})
    def ok(response):
        assert response.ok,'Browser setup API status '+str(response.status)
        return response.json()
    suffix=uuid.uuid4().hex[:12];channels=[];routes=[];preferences=None
    policy=ok(api.get('/api/attachments/settings'))
    try:
        prefs=p.request.new_context(base_url=BASE,extra_http_headers={'X-Relay-Client':'web'})
        ok(prefs.post('/api/auth/login',data={'username':'admin','password':credentials['admin_password']}))
        preferences=ok(prefs.get('/api/auth/me'))['preferences']
        ok(prefs.put('/api/auth/preferences',data={**preferences,'list_search':'','route_tag_filter':'','refresh_interval_seconds':0}))
        names=['Bulk first '+suffix,'Bulk second '+suffix]
        for i,name in enumerate(names):
            c=ok(api.post('/api/channels',data={'name':name,'kind':'telegram','config':{'bot_token':str(i)+':'+uuid.uuid4().hex,'chat_id':str(i+100),'message_thread_id':str(i+1),'proxy_type':'none'}}))
            channels.append(c['id'])
        route_names=['Bulk route first '+suffix,'Bulk route second '+suffix]
        for name,cid in zip(route_names,channels):
            routes.append(ok(api.post('/api/routes',data={'name':name,'channel_ids':[cid],'required_tag':'before','min_priority':2}))['id'])
        page.goto(BASE)
        page.get_by_label('Username',exact=True).fill('admin')
        page.get_by_label('Password',exact=True).fill(credentials['admin_password'])
        page.get_by_role('button',name='Sign in',exact=True).click()
        page.locator('nav').get_by_role('button',name='Channels',exact=True).click()
        page.get_by_label('Search channels and routes',exact=True).fill(suffix)
        page.get_by_role('button',name='Channel actions '+names[0],exact=True).click()
        page.get_by_role('menuitem',name='Clone channel '+names[0],exact=True).click()
        clone_dialog=page.get_by_role('dialog',name='Add channel',exact=True)
        expect(clone_dialog.get_by_label('Name',exact=True)).to_have_value(names[0]+' copy')
        cloned_name='Cloned channel '+suffix
        clone_dialog.get_by_label('Name',exact=True).fill(cloned_name)
        expect(clone_dialog.locator('#config-bot_token')).to_have_value('********')
        clone_dialog.get_by_role('button',name='Save',exact=True).click()
        expect(clone_dialog).to_have_count(0)
        copied=next(c for c in ok(api.get('/api/channels')) if c['name']==cloned_name);channels.append(copied['id'])
        assert copied['config']['chat_id']=='100' and copied['config']['message_thread_id']=='1'
        page.get_by_role('button',name='Select channels',exact=True).click()
        for name in names:page.get_by_label('Select channel '+name,exact=True).check()
        page.get_by_role('button',name='Edit selected',exact=True).click()
        dialog=page.get_by_role('dialog',name='Edit 2 channels',exact=True)
        dialog.get_by_label('Change Topic ID',exact=True).check()
        dialog.get_by_label('Topic ID',exact=True).fill('42')
        dialog.get_by_label('Change Bot token',exact=True).check()
        expect(dialog.get_by_label('Bot token',exact=True)).to_have_value('')
        replacement='9:'+uuid.uuid4().hex
        dialog.get_by_label('Bot token',exact=True).fill(replacement)
        dialog.get_by_role('button',name='Review changes',exact=True).click()
        expect(dialog.get_by_role('heading',name='Review changes',exact=True)).to_be_visible()
        assert replacement not in dialog.inner_text()
        dialog.get_by_role('button',name='Apply to 2 channels',exact=True).click()
        expect(dialog).to_have_count(0)
        updated={c['id']:c for c in ok(api.get('/api/channels'))}
        assert all(updated[cid]['config']['message_thread_id']=='42' for cid in channels[:2])
        assert updated[channels[2]]['config']['message_thread_id']=='1'
        assert [updated[cid]['config']['chat_id'] for cid in channels[:2]]==['100','101']

        proxy_names=['Proxy rotation '+str(i)+' '+suffix for i in range(13)]
        proxy_ids=[]
        for i,name in enumerate(proxy_names):
            value=ok(api.post('/api/channels',data={'name':name,'kind':'telegram','config':{
                'bot_token':str(i)+':'+uuid.uuid4().hex,'chat_id':str(i+200),'message_thread_id':str(i+10),
                'proxy_type':'http','proxy_host':'proxy','proxy_port':'3129',
                'proxy_username':'old-'+uuid.uuid4().hex,'proxy_password':'old-'+uuid.uuid4().hex}}))
            proxy_ids.append(value['id']);channels.append(value['id'])
        page.get_by_role('button',name='Refresh data',exact=True).click()
        page.get_by_role('button',name='Select channels',exact=True).click()
        for name in proxy_names:page.get_by_label('Select channel '+name,exact=True).check()
        page.get_by_role('button',name='Edit selected',exact=True).click()
        dialog=page.get_by_role('dialog',name='Edit 13 channels',exact=True)
        proxy_ip=socket.gethostbyname('proxy')
        for label,value in [('Proxy host',proxy_ip),('Proxy port','3128')]:
            dialog.get_by_label('Change '+label,exact=True).check()
            dialog.get_by_label(label,exact=True).fill(value)
        for label,key in [('Proxy login','proxy_username'),('Proxy password','proxy_password')]:
            dialog.get_by_label('Change '+label,exact=True).check()
            dialog.get_by_label(label,exact=True).fill(credentials[key])
        dialog.get_by_role('button',name='Review changes',exact=True).click()
        expect(dialog).to_contain_text('Unselected settings and credentials stay unchanged.')
        assert 'Recipient lists' not in dialog.inner_text()
        assert credentials['proxy_password'] not in dialog.inner_text()
        page.screenshot(path='/artifacts/bulk-proxy-credentials-review.png')
        dialog.get_by_role('button',name='Apply to 13 channels',exact=True).click()
        expect(dialog).to_have_count(0)
        rotated={c['id']:c for c in ok(api.get('/api/channels'))}
        for i,cid in enumerate(proxy_ids):
            assert rotated[cid]['config']['chat_id']==str(i+200)
            assert rotated[cid]['config']['message_thread_id']==str(i+10)
            assert rotated[cid]['config']['bot_token']=='********'
            assert rotated[cid]['config']['proxy_host']==proxy_ip
            assert rotated[cid]['config']['proxy_port']=='3128'

        page.locator('nav').get_by_role('button',name='Routes',exact=True).click()
        page.get_by_role('button',name='Route actions '+route_names[0],exact=True).click()
        page.get_by_role('menuitem',name='Clone route '+route_names[0],exact=True).click()
        route_dialog=page.get_by_role('dialog',name='Add route',exact=True)
        cloned_route_name='Cloned route '+suffix
        route_dialog.get_by_label('Name',exact=True).fill(cloned_route_name)
        route_dialog.get_by_role('button',name='Save',exact=True).click()
        key_dialog=page.get_by_role('dialog').filter(has=page.get_by_role('button',name='Close dialog',exact=True))
        # The independently generated route key is shown once after saving.
        expect(page.get_by_role('dialog')).to_have_count(1)
        page.get_by_role('button',name='Close dialog',exact=True).click()
        saved=ok(api.get('/api/routes'));original=next(r for r in saved if r['id']==routes[0]);cloned=next(r for r in saved if r['name']==cloned_route_name);routes.append(cloned['id'])
        assert cloned['slug']!=original['slug'] and cloned['channels']==original['channels']
        assert cloned['min_priority']==2
        page.get_by_role('button',name='Select routes',exact=True).click()
        for name in route_names:page.get_by_label('Select route '+name,exact=True).check()
        page.get_by_role('button',name='Edit selected',exact=True).click()
        dialog=page.get_by_role('dialog',name='Edit 2 routes',exact=True)
        dialog.get_by_label('Change Tag',exact=True).check()
        dialog.get_by_label('Tag',exact=True).fill('after')
        dialog.get_by_role('button',name='Review changes',exact=True).click()
        dialog.get_by_role('button',name='Apply to 2 routes',exact=True).click()
        expect(dialog).to_have_count(0)
        found={r['id']:r for r in ok(api.get('/api/routes'))}
        assert all(found[rid]['required_tag']=='after' for rid in routes[:2])
        assert found[routes[2]]['required_tag']=='before'
        page.set_viewport_size({'width':390,'height':844})
        page.get_by_role('button',name='Select routes',exact=True).click()
        page.get_by_label('Select route '+route_names[0],exact=True).check()
        assert page.evaluate('document.documentElement.scrollWidth<=window.innerWidth')
        page.get_by_label('Search channels and routes',exact=True).fill('no-match-'+suffix)
        expect(page.get_by_label('Selected routes',exact=True)).to_have_count(0)
        page.set_viewport_size({'width':1440,'height':1000})
        page.get_by_label('Search channels and routes',exact=True).fill('')
        page.locator('nav').get_by_role('button',name='Settings',exact=True).click()
        settings=page.locator('.attachment-settings')
        expect(settings.get_by_label('Accept file uploads',exact=True)).to_be_checked()
        settings.get_by_label('Accept file uploads',exact=True).uncheck()
        settings.get_by_role('button',name='Save attachment settings',exact=True).click()
        expect(settings.get_by_role('status')).to_have_text('Attachment settings saved')
        assert not ok(api.get('/api/attachments/settings'))['enabled']
        assert not errors,errors
        print('PASS: channel and route clones, reviewed bulk edits, untouched settings, hidden secrets, mobile selection/filter reset and administrator attachment controls',flush=True)
    finally:
        api.put('/api/attachments/settings',data={'enabled':policy['enabled'],'retain_history':policy['retain_history']})
        for rid in routes:api.delete('/api/routes/'+rid)
        for cid in channels:api.delete('/api/channels/'+cid)
        if preferences is not None:prefs.put('/api/auth/preferences',data=preferences)
        browser.close()
