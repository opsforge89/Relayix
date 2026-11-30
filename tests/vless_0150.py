"""Proxy link privacy and real core dispatch for Telegram diagnostics, text and files."""
import json
import os
import time
import urllib.error
import urllib.request
import uuid
from runtime import credentials

BASE = os.environ['RELAYIX_TEST_BASE_URL']
channels, routes = [], []


def request(path, data=None, method=None, headers=None):
    defaults = {'Authorization': 'Bearer ' + credentials['admin_token'],
                'Content-Type': 'application/json', 'X-Relay-Client': 'web'}
    defaults.update(headers or {})
    body = json.dumps(data).encode() if data is not None else None
    req = urllib.request.Request(BASE + path, data=body, method=method, headers=defaults)
    try:
        response = urllib.request.urlopen(req, timeout=30)
    except urllib.error.HTTPError as error:
        response = error
    with response:
        return response.status, json.load(response)


def ok(*args, **kwargs):
    status, value = request(*args, **kwargs)
    assert 200 <= status < 300, 'Proxy API request failed: ' + args[0]
    return value


def captures(path):
    with urllib.request.urlopen('http://mock:8000/received', timeout=5) as response:
        return [item for item in json.load(response) if item.get('path') == path]


def exercise(transport):
    capture_path = '/xhttp' if transport == 'xhttp' else '/vless'
    address = '@mock:8001?type=xhttp&security=none&mode=packet-up&path=%2Ftransport' if transport == 'xhttp' else '@mock:8002?type=tcp&security=none'
    link = 'vless://' + credentials['vless_uuid'] + address
    config = {'bot_token': credentials['telegram_token'], 'chat_id': '-100123',
              'proxy_type': 'vless', 'vless_url': link, 'message_thread_id': '42'}
    spec = {'name': 'Proxy fixture ' + uuid.uuid4().hex, 'kind': 'telegram', 'config': config}
    legacy = {**config, 'proxy_type': 'mtproto', 'proxy_host': 'mock', 'proxy_port': '8001',
              'proxy_secret': uuid.uuid4().hex, 'api_id': '12345', 'api_hash': uuid.uuid4().hex}
    legacy.pop('vless_url')
    cid = ok('/api/channels', {**spec, 'config': legacy})['id']
    channels.append(cid)
    stale = next(item for item in ok('/api/channels') if item['id'] == cid)['config']
    assert stale['proxy_secret'] == stale['api_hash'] == '********'
    stale.update(proxy_type='vless', vless_url=link)
    draft = {'id': cid, 'kind': 'telegram', 'config': stale}
    status, error = request('/api/channels/diagnose', draft)
    assert status == 400 and error['error'].endswith('Bot token')
    stale['bot_token'] = credentials['telegram_token']
    diagnostic = ok('/api/channels/diagnose', draft)
    steps = {item['name']: item['status'] for item in diagnostic['steps']}
    assert steps['configuration'] == 'passed' and steps['transport'] == 'failed'
    ok('/api/channels/' + cid, {**spec, 'config': stale}, method='PUT')
    masked = next(item for item in ok('/api/channels') if item['id'] == cid)['config']
    assert masked['vless_url'] == masked['bot_token'] == '********'
    assert not {'proxy_host', 'proxy_port', 'proxy_secret', 'api_id', 'api_hash'} & masked.keys()
    ok('/api/channels/' + cid, {**spec, 'config': masked}, method='PUT')
    retargeted = {**masked, 'vless_url': link + '#different'}
    assert request('/api/channels/' + cid, {**spec, 'config': retargeted}, method='PUT')[0] == 400
    bundle = ok('/api/config/export')
    assert link not in json.dumps(bundle) and credentials['vless_uuid'] not in json.dumps(bundle)
    for wrong in ('http://proxy.example.org', link + '&security=tls', link + '&extra=%7B%7D'):
        status, result = request('/api/channels', {**spec, 'config': {**config, 'vless_url': wrong}})
        assert status == 400 and wrong not in json.dumps(result)
    before = len(captures(capture_path))
    diagnostic = ok('/api/channels/' + cid + '/diagnose', {})
    steps = {item['name']: item['status'] for item in diagnostic['steps']}
    assert steps['configuration'] == 'passed' and steps['transport'] == 'failed'
    assert not diagnostic['sent'] and len(captures(capture_path)) > before
    before = len(captures(capture_path))
    status, result = request('/api/channels/' + cid + '/test', {})
    assert status == 502 and len(captures(capture_path)) > before
    assert link not in json.dumps(result) and credentials['telegram_token'] not in json.dumps(result)
    route = ok('/api/routes', {'name': 'Proxy files fixture', 'channel_ids': [cid]})
    routes.append(route['id'])
    boundary = 'relayix' + uuid.uuid4().hex
    body = ('--' + boundary + '\r\nContent-Disposition: form-data; name="files"; filename="fixture.txt"\r\n'
            'Content-Type: text/plain\r\n\r\nfile fixture\r\n--' + boundary + '--\r\n').encode()
    before = len(captures(capture_path))
    req = urllib.request.Request(BASE + route['endpoint'] + '/files', data=body,
                                 headers={'Content-Type': 'multipart/form-data; boundary=' + boundary,
                                          'X-Relay-Key': route['token']})
    with urllib.request.urlopen(req, timeout=15) as response:
        assert response.status == 200
    deadline = time.monotonic() + 20
    while len(captures(capture_path)) == before:
        assert time.monotonic() < deadline, 'Attachment did not reach the configured proxy'
        time.sleep(.1)
    assert all(item['authenticated'] and item['destination'] == 'api.telegram.org' and item['port'] == 443 for item in captures(capture_path))
    print('PASS: masked proxy link, safe exports and edits, real VLESS ' + transport + ' dispatch for diagnostics, messages and attachments')


try:
    for transport in ('xhttp', 'tcp'):
        exercise(transport)
finally:
    for rid in routes:
        request('/api/routes/' + rid, method='DELETE')
    for cid in channels:
        request('/api/channels/' + cid, method='DELETE')
