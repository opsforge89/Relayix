"""Signed GitHub delivery and independent optional recipient conditions."""
import hashlib
import hmac
import json
import uuid


def verify(api, anonymous):
    channels = []
    route = None
    suffix = uuid.uuid4().hex[:8]
    try:
        for index in range(3):
            channels.append(api.ok('/api/channels', {'name': f'GitHub rule {index} {suffix}', 'kind': 'webhook', 'config': {'url': f'http://mock:8000/github-rules-{suffix}-{index}'}}, 'POST')['id'])
        rules = {
            channels[0]: {},
            channels[1]: {'event_type': '', 'action': 'published', 'repository': 'team/project'},
            channels[2]: {'event_type': 'release'},
        }
        route = api.ok('/api/routes', {'name': 'GitHub rules ' + suffix, 'source_kind': 'github', 'channel_ids': channels[:2], 'fallback_channel_ids': channels[2:], 'recipient_rules': rules}, 'POST')
        assert route['source_kind'] == 'github'
        preview = api.ok(f"/api/routes/{route['id']}/preview", {'title': 'Pull request opened', 'message': 'Example', 'event_type': 'pull_request', 'action': 'opened', 'repository': 'team/project'}, 'POST')
        assert preview['would_queue'] == 1
        recipients = {row['id']: row for row in preview['routing']['recipients']}
        assert recipients[channels[0]]['would_queue']
        assert recipients[channels[1]]['reason'] == 'rule_mismatch' and 'action' in recipients[channels[1]]['explanation']
        assert preview['routing']['fallback_recipients'][0]['reason'] == 'rule_mismatch'
        preview = api.ok(f"/api/routes/{route['id']}/preview", {'title': 'Release', 'message': 'Example', 'event_type': 'release', 'action': 'published', 'repository': 'team/project'}, 'POST')
        assert preview['would_queue'] == 2
        assert preview['routing']['fallback_recipients'][0]['eligible']
        payload = {'action': 'published', 'repository': {'full_name': 'team/project', 'html_url': 'https://github.com/team/project'}, 'release': {'name': 'Release v1', 'tag_name': 'v1', 'html_url': 'https://github.com/team/project/releases/tag/v1'}}
        raw = json.dumps(payload).encode()
        signature = 'sha256=' + hmac.new(route['token'].encode(), raw, hashlib.sha256).hexdigest()
        headers = {'X-GitHub-Event': 'release', 'X-GitHub-Delivery': str(uuid.uuid4()), 'X-Hub-Signature-256': signature}
        assert anonymous.request(route['github_endpoint'], payload, 'POST', {**headers, 'X-Hub-Signature-256': 'sha256=' + '0'*64})[0] == 401
        accepted = anonymous.ok(route['github_endpoint'], payload, 'POST', headers)
        assert accepted['queued'] == 2
        assert accepted['routing']['fallback_recipients'][0]['eligible']
        assert anonymous.ok(route['github_endpoint'], payload, 'POST', headers)['duplicate']
        assert route['token'] not in json.dumps(accepted)
        invalid = {'name': 'Invalid rules', 'channel_ids': channels[:1], 'recipient_rules': {channels[1]: {'action': 'published'}}}
        assert api.request('/api/routes', invalid, 'POST')[0] == 400
        print('PASS: optional event type, recipient conditions, preview explanations, fallback eligibility, signed GitHub delivery and deduplication', flush=True)
    finally:
        if route:
            api.ok('/api/routes/' + route['id'], method='DELETE')
        for channel in channels:
            api.ok('/api/channels/' + channel, method='DELETE')
