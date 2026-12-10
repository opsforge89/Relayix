"""Recipient rules remain editable and explain routing in the browser preview."""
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
        for index in range(2):
            channels.append(ok(api.post('/api/channels', data={'name': f'Rule browser {index} {suffix}', 'kind': 'webhook', 'config': {'url': f'http://mock:8000/rule-browser-{suffix}-{index}'}}))['id'])
        route = ok(api.post('/api/routes', data={'name': 'Rule browser route ' + suffix, 'channel_ids': channels, 'source_kind': 'github'}))
        page.goto(BASE)
        page.get_by_label('Username', exact=True).fill('admin')
        page.get_by_label('Password', exact=True).fill(credentials['admin_password'])
        page.get_by_role('button', name='Sign in', exact=True).click()
        page.locator('nav').get_by_role('button', name='Routes', exact=True).click()
        page.get_by_role('button', name=route['route_name'], exact=True).click()
        drawer = page.get_by_role('dialog', name='Route details', exact=True)
        drawer.get_by_role('tab', name='Settings', exact=True).click()
        editor = page.get_by_role('dialog', name='Route details', exact=True)
        expect(editor.get_by_label('Webhook source', exact=True)).to_have_value('github')
        expect(editor.get_by_label('Event type for Rule browser 1 ' + suffix, exact=True)).to_have_value('')
        editor.get_by_label('Action for Rule browser 1 ' + suffix, exact=True).fill('published')
        editor.get_by_role('button', name='Save', exact=True).click()
        page.get_by_role('button', name=route['route_name'], exact=True).click()
        drawer = page.get_by_role('dialog', name='Route details', exact=True)
        drawer.get_by_role('button', name='Test route', exact=True).click()
        preview = page.get_by_role('dialog', name='Test webhook', exact=True)
        preview.get_by_role('button', name='Preview routing and messages', exact=True).click()
        expect(preview.get_by_label('Routing result', exact=True)).to_contain_text('expected "published"')
        preview.get_by_label('Action (optional)', exact=True).fill('published')
        preview.get_by_role('button', name='Preview routing and messages', exact=True).click()
        expect(preview.get_by_label('Routing result', exact=True)).to_contain_text('2 would queue')
        expect(preview.get_by_label('Event type (optional)', exact=True)).to_have_value('')
        page.screenshot(path='/artifacts/github-recipient-rules.png', full_page=True)
        print('PASS: optional event type, recipient editor and explained preview in Chromium', flush=True)
    finally:
        if route:
            api.delete('/api/routes/' + route['id'])
        for channel in channels:
            api.delete('/api/channels/' + channel)
        browser.close()
