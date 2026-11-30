#!/usr/bin/env python3
"""Send an optional private release result without exposing notification credentials."""
import json
import os
from pathlib import Path
import re
import sys
import tomllib
import urllib.error
import urllib.request


def message(settings, version):
    verification = settings.get('VERIFY_RESULT', '')
    publication = settings.get('PUBLISH_RESULT', '')
    published = settings.get('RELEASE_PUBLISHED', '')
    if verification == 'failure':
        result = 'Verification failed; publication skipped.'
    elif verification == 'cancelled' or publication == 'cancelled':
        result = 'Release workflow cancelled.'
    elif publication == 'failure':
        result = 'Publication failed.'
    elif verification == 'success' and publication == 'success' and published == 'true':
        result = 'Published successfully.'
    else:
        result = 'Publication skipped.'
    text = f'Relayix {version} Beta\n{result}\n{settings["RELEASE_RUN_URL"]}'
    if result == 'Published successfully.':
        text += '\n' + settings['RELEASE_REPOSITORY_URL'] + '/releases/tag/v' + version
    return text


def notify(settings, opener=urllib.request.urlopen):
    token = settings.get('TELEGRAM_BOT_TOKEN', '').strip()
    chat_id = settings.get('TELEGRAM_CHAT_ID', '').strip()
    if not token or not chat_id:
        print('Telegram release notifications are not configured; skipping.')
        return False
    if not re.fullmatch(r'\d+:[A-Za-z0-9_-]{20,}', token) or len(chat_id) > 128 or any(ord(c) < 32 for c in chat_id):
        raise ValueError('Invalid Telegram notification settings')
    version = settings.get('RELEASE_VERSION', '')
    if not version:
        version = tomllib.loads((Path(__file__).resolve().parents[1] / 'Cargo.toml').read_text())['package']['version']
    payload = json.dumps({'chat_id': chat_id, 'text': message(settings, version),
                          'link_preview_options': {'is_disabled': True}}).encode()
    request = urllib.request.Request('https://api.telegram.org/bot' + token + '/sendMessage',
                                     data=payload, headers={'Content-Type': 'application/json'})
    try:
        with opener(request, timeout=15) as response:
            body = response.read(65537)
        if len(body) > 65536 or json.loads(body).get('ok') is not True:
            raise ValueError('Rejected notification')
    except (urllib.error.URLError, OSError, ValueError, AttributeError):
        raise RuntimeError('Telegram notification failed; check the configured bot and chat access') from None
    print('Telegram release result delivered.')
    return True


if __name__ == '__main__':
    try:
        notify(os.environ)
    except (OSError, ValueError, RuntimeError, KeyError):
        print('::warning::Release notification could not be delivered. Check the Telegram notification secrets and bot access.')
        sys.exit(1)
