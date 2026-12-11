"""GitLab route setup and optional delivery conditions are visible in the browser."""
import os
import uuid
from playwright.sync_api import sync_playwright, expect
from runtime import credentials

BASE = os.environ['RELAYIX_TEST_BASE_URL']
suffix = uuid.uuid4().hex[:8]
with sync_playwright() as playwright:
    browser = playwright.chromium.launch()
    page = browser.new_page(viewport={'width': 1280, 'height': 900})
    page.set_default_timeout(15000)
    api = playwright.request.new_context(base_url=BASE, extra_http_headers={'Authorization': 'Bearer ' + credentials['admin_token'], 'X-Relay-Client': 'web'})
    channels, route = [], None

    def ok(response):
        assert response.ok, response.text()
        return response.json()

    try:
        channels.append(ok(api.post('/api/channels', data={'name': 'GitLab browser ' + suffix, 'kind': 'webhook', 'config': {'url': f'http://mock:8000/gitlab-browser-{suffix}'}}))['id'])
        route = ok(api.post('/api/routes', data={'name': 'GitLab browser route ' + suffix, 'channel_ids': channels, 'source_kind': 'gitlab'}))
        page.goto(BASE)
        page.get_by_label('Username', exact=True).fill('admin')
        page.get_by_label('Password', exact=True).fill(credentials['admin_password'])
        page.get_by_role('button', name='Sign in', exact=True).click()
        page.locator('nav').get_by_role('button', name='Routes', exact=True).click()
        page.get_by_role('button', name=route['route_name'], exact=True).click()
        drawer = page.get_by_role('dialog', name='Route details', exact=True)
        drawer.get_by_role('tab', name='Settings', exact=True).click()
        expect(drawer.get_by_label('Webhook source', exact=True)).to_have_value('gitlab')
        expect(drawer.get_by_label('GitLab signing token (optional)', exact=True)).to_be_visible()
        expect(drawer.get_by_label('Event type for GitLab browser ' + suffix, exact=True)).to_have_value('')
        drawer.get_by_role('tab', name='Integration', exact=True).click()
        expect(drawer.get_by_text(route['gitlab_endpoint'], exact=False)).to_be_visible()
        print('PASS: GitLab source, signing token setting, optional event type and webhook URL in browser', flush=True)
    finally:
        if route:
            api.delete('/api/routes/' + route['id'])
        for channel in channels:
            api.delete('/api/channels/' + channel)
        browser.close()
