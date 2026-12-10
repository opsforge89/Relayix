"""Resource discovery, account pins and independent filters in the actual runtime."""
import os
import uuid
from playwright.sync_api import sync_playwright, expect
from runtime import credentials

BASE = os.environ['RELAYIX_TEST_BASE_URL']
with sync_playwright() as p:
    browser = p.chromium.launch()
    page = browser.new_page(viewport={'width': 1680, 'height': 1100})
    page.set_default_timeout(15000)
    errors = []
    page.on('pageerror', lambda error: errors.append(str(error)))
    api = p.request.new_context(base_url=BASE, extra_http_headers={'Authorization': 'Bearer ' + credentials['admin_token'], 'X-Relay-Client': 'web'})
    session = p.request.new_context(base_url=BASE, extra_http_headers={'X-Relay-Client': 'web'})
    channels, routes, preferences = [], [], None
    suffix = uuid.uuid4().hex[:10]

    def ok(response):
        assert response.ok, 'Discovery fixture request failed: ' + str(response.status)
        return response.json()

    def nav(name):
        page.locator('nav').get_by_role('button', name=name, exact=True).click()

    def save_action(action):
        with page.expect_response(lambda response: response.url.endswith('/api/auth/preferences') and response.request.method == 'PUT') as response:
            action()
        assert response.value.ok

    def fits():
        assert page.evaluate('document.documentElement.scrollWidth <= window.innerWidth')
        for title in page.locator('.resource-list .resource-name').all():
            assert title.evaluate('el => el.scrollWidth <= el.clientWidth + 1')

    try:
        ok(session.post('/api/auth/login', data={'username': 'admin', 'password': credentials['admin_password']}))
        preferences = ok(session.get('/api/auth/me'))['preferences']
        ok(session.put('/api/auth/preferences', data={**preferences, 'channel_list': {}, 'route_list': {}, 'pinned_channels': [], 'pinned_routes': [], 'route_tag_filter': '', 'refresh_interval_seconds': 0}))
        for i in range(8):
            kind = 'telegram' if i < 4 else 'webhook'
            config = {'bot_token': str(i) + ':' + uuid.uuid4().hex, 'chat_id': str(-1007300-i), 'message_thread_id': str(730+i)} if kind == 'telegram' else {'url': 'http://mock:8000/discovery-' + suffix}
            name = 'Discovery destination ' + str(i) + ' ' + suffix
            channels.append({**ok(api.post('/api/channels', data={'name': name, 'kind': kind, 'config': config, 'enabled': i != 3})), 'name': name})
        for i in range(14):
            routes.append(ok(api.post('/api/routes', data={'name': 'Monitoring integration flow with a readable full name ' + str(i) + ' ' + suffix, 'channel_ids': [channels[i % 7]['id']], 'fallback_channel_ids': [channels[7]['id']], 'required_tag': 'statistics' if i % 2 == 0 else 'support', 'enabled': i != 13})))
        for route in routes:
            route['name'] = route['route_name']
        page.goto(BASE)
        page.get_by_label('Username', exact=True).fill('admin')
        page.get_by_label('Password', exact=True).fill(credentials['admin_password'])
        page.get_by_role('button', name='Sign in', exact=True).click()
        expect(page.get_by_label('Delivery issues', exact=True)).to_be_visible()
        nav('Channels')
        save_action(lambda: page.get_by_label('Search channels', exact=True).fill(suffix))
        expect(page.locator('.channel-card')).to_have_count(8)
        expect(page.locator('.integration-catalog-disclosure')).not_to_have_attribute('open', '')
        save_action(lambda: page.get_by_label('Filter channels by service', exact=True).select_option('telegram'))
        expect(page.locator('.channel-card')).to_have_count(4)
        save_action(lambda: page.get_by_label('Filter channels by status', exact=True).select_option('active'))
        expect(page.locator('.channel-card')).to_have_count(3)
        save_action(lambda: page.get_by_role('button', name='Reset filters', exact=True).click())
        save_action(lambda: page.get_by_label('Search channels', exact=True).fill('-1007301'))
        expect(page.locator('.channel-card')).to_have_count(1)
        expect(page.locator('.channel-card')).to_contain_text(channels[1]['name'])
        save_action(lambda: page.get_by_role('button', name='Pin channel ' + channels[1]['name'], exact=True).click())
        save_action(lambda: page.get_by_label('Search channels', exact=True).fill('731'))
        expect(page.locator('.channel-card')).to_have_count(1)
        nav('Routes')
        expect(page.get_by_label('Search routes', exact=True)).to_have_value('')
        save_action(lambda: page.get_by_label('Search routes', exact=True).fill(suffix))
        save_action(lambda: page.get_by_label('Filter routes by channel', exact=True).select_option(channels[7]['id']))
        expect(page.locator('.route-row')).to_have_count(14)
        save_action(lambda: page.get_by_label('Filter routes by tag', exact=True).select_option('statistics'))
        expect(page.locator('.route-row')).to_have_count(7)
        save_action(lambda: page.get_by_role('button', name='Pin route ' + routes[0]['name'], exact=True).click())
        save_action(lambda: page.get_by_label('Sort routes', exact=True).select_option('name'))
        fits()
        page.screenshot(path='/artifacts/discovery-routes-desktop.png', full_page=True)
        for width in [1280, 390, 320]:
            page.set_viewport_size({'width': width, 'height': 1000})
            fits()
        page.screenshot(path='/artifacts/discovery-routes-mobile.png', full_page=True)
        page.set_viewport_size({'width': 1680, 'height': 1100})
        page.reload()
        nav('Routes')
        expect(page.get_by_label('Search routes', exact=True)).to_have_value(suffix)
        expect(page.get_by_label('Filter routes by channel', exact=True)).to_have_value(channels[7]['id'])
        expect(page.get_by_label('Sort routes', exact=True)).to_have_value('name')
        nav('Channels')
        expect(page.get_by_label('Search channels', exact=True)).to_have_value('731')
        expect(page.locator('.channel-card')).to_have_count(1)
        save_action(lambda: page.get_by_role('button', name='View routes for ' + channels[1]['name'], exact=True).click())
        expect(page.get_by_role('heading', name='Routes', exact=True)).to_be_visible()
        expect(page.get_by_label('Search routes', exact=True)).to_have_value('')
        expect(page.get_by_label('Filter routes by tag', exact=True)).to_have_value('')
        expect(page.get_by_label('Filter routes by channel', exact=True)).to_have_value(channels[1]['id'])
        expect(page.locator('.route-row')).to_have_count(2)
        nav('Dashboard')
        expect(page.get_by_role('heading', name='Pinned channels', exact=False)).to_be_visible()
        expect(page.get_by_role('heading', name='Pinned routes', exact=False)).to_be_visible()
        expect(page.locator('.dashboard-configuration .channel-card')).to_have_count(1)
        expect(page.locator('.dashboard-configuration .route-row')).to_have_count(1)
        expect(page.locator('.dashboard-configuration .channel-card')).to_contain_text(channels[1]['name'])
        expect(page.locator('.dashboard-configuration .route-row')).to_contain_text(routes[0]['name'])
        page.screenshot(path='/artifacts/discovery-dashboard-desktop.png', full_page=True)
        save_action(lambda: page.locator('.dashboard-configuration').get_by_role('button', name='Filter tag statistics', exact=True).click())
        expect(page.get_by_role('heading', name='Routes', exact=True)).to_be_visible()
        expect(page.get_by_label('Filter routes by tag', exact=True)).to_have_value('statistics')
        nav('Dashboard')
        for width in [390, 320]:
            page.set_viewport_size({'width': width, 'height': 1000})
            fits()
        nav('Channels')
        fits()
        page.screenshot(path='/artifacts/discovery-channels-mobile.png', full_page=True)
        page.set_viewport_size({'width': 1680, 'height': 1100})
        page.screenshot(path='/artifacts/discovery-channels-desktop.png', full_page=True)
        stored = ok(session.get('/api/auth/me'))['preferences']
        assert stored['pinned_channels'] == [channels[1]['id']]
        assert stored['pinned_routes'] == [routes[0]['id']]
        assert stored['channel_list']['search'] == '731'
        assert not errors, errors
        print('PASS: independent saved discovery filters, destination/topic/fallback search, pins, channel drill-down, readable names and 320px layouts')
    finally:
        for route in routes:
            api.delete('/api/routes/' + route['id'])
        for channel in channels:
            api.delete('/api/channels/' + channel['id'])
        if preferences is not None:
            session.put('/api/auth/preferences', data=preferences)
        browser.close()
