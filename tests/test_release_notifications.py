"""Release result reporting and credential redaction without sending messages."""
import contextlib
import importlib.util
import io
import json
from pathlib import Path
import secrets
import unittest
import urllib.error

spec = importlib.util.spec_from_file_location('notify_release', Path(__file__).resolve().parents[1] / 'scripts/notify_release.py')
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class Notifications(unittest.TestCase):
    def settings(self):
        return {'TELEGRAM_BOT_TOKEN': '12345:' + secrets.token_urlsafe(32), 'TELEGRAM_CHAT_ID': '-100123',
                'RELEASE_VERSION': '0.15.1', 'VERIFY_RESULT': 'success', 'PUBLISH_RESULT': 'success',
                'RELEASE_PUBLISHED': 'true', 'RELEASE_RUN_URL': 'https://github.com/example/project/actions/runs/1',
                'RELEASE_REPOSITORY_URL': 'https://github.com/example/project'}

    def test_missing_secrets_do_not_make_requests(self):
        def forbidden(*args, **kwargs):
            raise AssertionError('Unconfigured notifications must not send requests')
        for absent in ('TELEGRAM_BOT_TOKEN', 'TELEGRAM_CHAT_ID'):
            settings = self.settings()
            del settings[absent]
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertFalse(module.notify(settings, forbidden))

    def test_only_successful_publication_is_reported_as_published(self):
        for verification, publication, published, expected in [
            ('success', 'success', 'true', 'Published successfully.'),
            ('failure', 'skipped', '', 'Verification failed'),
            ('success', 'failure', 'true', 'Publication failed'),
            ('cancelled', 'skipped', '', 'cancelled'),
            ('success', 'success', 'false', 'Publication skipped'),
        ]:
            settings = {**self.settings(), 'VERIFY_RESULT': verification, 'PUBLISH_RESULT': publication,
                        'RELEASE_PUBLISHED': published}
            text = module.message(settings, '0.15.1')
            self.assertIn(expected, text)
            self.assertIn(settings['RELEASE_RUN_URL'], text)
            self.assertEqual('/releases/tag/' in text, expected == 'Published successfully.')

    def test_request_uses_the_private_chat_without_printing_secrets(self):
        settings = self.settings()
        seen = []

        def opener(request, timeout):
            seen.append((request, timeout))
            return io.BytesIO(b'{"ok":true}')

        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            self.assertTrue(module.notify(settings, opener))
        request, timeout = seen[0]
        self.assertEqual(timeout, 15)
        payload = json.loads(request.data)
        self.assertEqual(payload['chat_id'], settings['TELEGRAM_CHAT_ID'])
        self.assertNotIn(settings['TELEGRAM_BOT_TOKEN'], payload['text'])
        self.assertNotIn(settings['TELEGRAM_BOT_TOKEN'], output.getvalue())
        self.assertNotIn(settings['TELEGRAM_CHAT_ID'], output.getvalue())

    def test_transport_errors_and_rejected_bodies_do_not_expose_credentials(self):
        settings = self.settings()

        def failed(request, timeout):
            raise urllib.error.URLError(request.full_url)

        def rejected(request, timeout):
            return io.BytesIO(json.dumps({'ok': False, 'description': settings['TELEGRAM_BOT_TOKEN']}).encode())

        for opener in (failed, rejected):
            with self.assertRaises(RuntimeError) as caught:
                module.notify(settings, opener)
            self.assertNotIn(settings['TELEGRAM_BOT_TOKEN'], str(caught.exception))
            self.assertNotIn(settings['TELEGRAM_CHAT_ID'], str(caught.exception))


if __name__ == '__main__':
    unittest.main()
