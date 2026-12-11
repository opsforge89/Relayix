"""GitLab webhook authentication, normalization and optional recipient rules."""
import base64
import hashlib
import hmac
import json
import os
import time
import uuid


def verify(api, anonymous):
    channels, routes = [], []
    suffix = uuid.uuid4().hex[:8]
    try:
        for index in range(2):
            channels.append(api.ok('/api/channels', {'name': f'GitLab rule {index} {suffix}', 'kind': 'webhook', 'config': {'url': f'http://mock:8000/gitlab-rules-{suffix}-{index}'}}, 'POST')['id'])
        payload = {'object_kind': 'merge_request', 'object_attributes': {'action': 'open', 'title': 'Review change', 'url': 'https://gitlab.example/team/project/-/merge_requests/1'}, 'project': {'path_with_namespace': 'team/project', 'web_url': 'https://gitlab.example/team/project'}}
        rules = {channels[1]: {'action': 'merge', 'repository': 'team/project'}}
        legacy = api.ok('/api/routes', {'name': 'GitLab legacy ' + suffix, 'source_kind': 'gitlab', 'channel_ids': channels, 'recipient_rules': rules}, 'POST')
        routes.append(legacy['id'])
        preview = api.ok(f"/api/routes/{legacy['id']}/preview", {'title': 'Review change', 'message': 'Example', 'event_type': 'merge_request', 'action': 'open', 'repository': 'team/project'}, 'POST')
        assert preview['would_queue'] == 1
        headers = {'X-Gitlab-Event': 'Merge Request Hook', 'X-Gitlab-Token': legacy['token'], 'Idempotency-Key': str(uuid.uuid4())}
        assert anonymous.request(legacy['gitlab_endpoint'], payload, 'POST', {**headers, 'X-Gitlab-Token': 'wrong'})[0] == 401
        accepted = anonymous.ok(legacy['gitlab_endpoint'], payload, 'POST', headers)
        assert accepted['queued'] == 1
        assert anonymous.ok(legacy['gitlab_endpoint'], payload, 'POST', headers)['duplicate']
        assert legacy['token'] not in json.dumps(accepted)
        key = os.urandom(32)
        signing_token = 'whsec_' + base64.b64encode(key).decode()
        signed = api.ok('/api/routes', {'name': 'GitLab signed ' + suffix, 'source_kind': 'gitlab', 'channel_ids': channels[:1], 'gitlab_signing_token': signing_token}, 'POST')
        routes.append(signed['id'])
        message_id, timestamp = str(uuid.uuid4()), str(int(time.time()))
        body = json.dumps(payload).encode()
        signature = 'v1,' + base64.b64encode(hmac.new(key, message_id.encode() + b'.' + timestamp.encode() + b'.' + body, hashlib.sha256).digest()).decode()
        signed_headers = {'X-Gitlab-Event': 'Merge Request Hook', 'webhook-id': message_id, 'webhook-timestamp': timestamp, 'webhook-signature': signature}
        assert anonymous.request(signed['gitlab_endpoint'], payload, 'POST', {**signed_headers, 'webhook-signature': 'v1,invalid'})[0] == 401
        assert anonymous.request(signed['gitlab_endpoint'], payload, 'POST', {'X-Gitlab-Event': 'Merge Request Hook', 'X-Gitlab-Token': signed['token'], 'webhook-id': message_id})[0] == 401
        assert anonymous.request(signed['gitlab_endpoint'], payload, 'POST', {**signed_headers, 'webhook-timestamp': str(int(timestamp)-3600)})[0] == 401
        accepted = anonymous.ok(signed['gitlab_endpoint'], payload, 'POST', signed_headers)
        assert accepted['queued'] == 1
        assert anonymous.ok(signed['gitlab_endpoint'], payload, 'POST', signed_headers)['duplicate']
        assert signing_token not in json.dumps(accepted)
        row = next(item for item in api.ok('/api/routes') if item['id'] == signed['id'])
        assert row['gitlab_signing_configured'] and row['gitlab_legacy_configured']
        assert signing_token not in json.dumps(row)
        api.ok('/api/routes/' + signed['id'], {'name': row['name'], 'source_kind': 'gitlab', 'channel_ids': channels[:1], 'gitlab_clear_signing_token': True}, 'PUT')
        legacy_headers = {'X-Gitlab-Event': 'Merge Request Hook', 'X-Gitlab-Token': signed['token'], 'Idempotency-Key': str(uuid.uuid4())}
        assert anonymous.ok(signed['gitlab_endpoint'], payload, 'POST', legacy_headers)['queued'] == 1
        print('PASS: GitLab secret and signing token modes, routing rules, preview, replay window and deduplication', flush=True)
    finally:
        for route in routes:
            api.ok('/api/routes/' + route, method='DELETE')
        for channel in channels:
            api.ok('/api/channels/' + channel, method='DELETE')
