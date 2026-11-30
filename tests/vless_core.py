"""Exercise the packaged core, without contacting an external network."""
import base64
import copy
import json
from pathlib import Path
import secrets
import socket
import subprocess
import tarfile
import tempfile
import threading
import time
import urllib.request
import uuid
from xhttp_fixture import server
from vless_fixture import server as tcp_server

binary = '/usr/local/bin/sing-box-lx'
identifier = str(uuid.uuid4())
received = []
peer = server(identifier, received, threading.Lock(), ('127.0.0.1', 0),
              b'HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok')
threading.Thread(target=peer.serve_forever, daemon=True).start()
tcp_peer = tcp_server(identifier, received, threading.Lock(), ('127.0.0.1', 0),
                      b'HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok')
threading.Thread(target=tcp_peer.serve_forever, daemon=True).start()
with tempfile.TemporaryDirectory(prefix='relayix-core-') as folder:
    with socket.socket() as reservation:
        reservation.bind(('127.0.0.1', 0))
        port = reservation.getsockname()[1]
    password = secrets.token_hex(24)
    config = {
        'log': {'disabled': True},
        'inbounds': [{'type': 'http', 'tag': 'local', 'listen': '127.0.0.1', 'listen_port': port,
                      'users': [{'username': 'relayix', 'password': password}]}],
        'outbounds': [{'type': 'vless', 'tag': 'proxy', 'server': '127.0.0.1', 'server_port': peer.server_port,
                       'uuid': identifier, 'connect_timeout': '10s',
                       'transport': {'type': 'xhttp', 'path': '/transport', 'mode': 'packet-up'}}],
        'route': {'final': 'proxy'},
    }
    path = Path(folder) / 'config.json'
    for transport in ('xhttp', 'tcp'):
        for security in ('none', 'tls', 'reality'):
            modes = ('auto', 'packet-up', 'stream-up', 'stream-one') if transport == 'xhttp' else ('',)
            flows = ('', 'xtls-rprx-vision') if transport == 'tcp' and security != 'none' else ('',)
            for mode in modes:
                for flow in flows:
                    candidate = copy.deepcopy(config)
                    outbound = candidate['outbounds'][0]
                    if transport == 'xhttp':
                        outbound['transport']['mode'] = mode
                    else:
                        del outbound['transport']
                    if flow:
                        outbound['flow'] = flow
                    if security != 'none':
                        outbound['tls'] = {'enabled': True, 'server_name': 'front.example.org',
                                           'utls': {'enabled': True, 'fingerprint': 'chrome'}}
                    if security == 'reality':
                        outbound['tls']['reality'] = {'enabled': True, 'public_key': base64.urlsafe_b64encode(bytes([7] * 32)).decode().rstrip('='), 'short_id': '0123abcd'}
                    path.write_text(json.dumps(candidate))
                    result = subprocess.run([binary, 'check', '-c', str(path)], capture_output=True, timeout=10)
                    assert result.returncode == 0, 'Packaged core rejected generated profile: ' + transport + '/' + security + '/' + mode + '/' + flow
    for capture_path, target in [('/xhttp', peer), ('/vless', tcp_peer)]:
        config['outbounds'][0]['server_port'] = target.server_port
        if capture_path == '/vless':
            del config['outbounds'][0]['transport']
        path.write_text(json.dumps(config))
        process = subprocess.Popen([binary, 'run', '-c', str(path)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            deadline = time.monotonic() + 5
            while True:
                assert process.poll() is None, 'Core exited during startup'
                try:
                    with socket.create_connection(('127.0.0.1', port), timeout=.2):
                        break
                except OSError:
                    assert time.monotonic() < deadline, 'Core did not start'
                    time.sleep(.05)
            proxy = f'http://relayix:{password}@127.0.0.1:{port}'
            client = urllib.request.build_opener(urllib.request.ProxyHandler({'http': proxy}))
            with client.open('http://fixture.invalid/check', timeout=10) as response:
                assert response.read() == b'ok'
            assert received[-1] == {'path': capture_path, 'authenticated': True, 'destination': 'fixture.invalid', 'port': 80}
        finally:
            process.terminate()
            process.wait(timeout=5)
peer.shutdown()
tcp_peer.shutdown()
licenses = Path('/usr/share/doc/relayix/licenses/sing-box-lx')
assert all((licenses / name).is_file() for name in ('LICENSE', 'COPYING', 'SOURCE.txt', 'BUILDINFO.txt', 'source.tar.gz'))
build_info = (licenses / 'BUILDINFO.txt').read_text().splitlines()
assert any(line.split()[:3] == ['mod', 'github.com/sagernet/sing-box', 'v1.14.4-lx.40'] for line in build_info)
with tarfile.open(licenses / 'source.tar.gz') as archive:
    names = set(archive.getnames())
assert 'source/go.mod' in names and 'source/submodules/utls/go.mod' in names
assert any(name.startswith('modules/') and name.endswith('/go.mod') for name in names)
print('PASS: packaged core profiles, authenticated VLESS TCP/XHTTP exchange and corresponding sources')
