"""A bounded packet-up VLESS peer for isolated core and application checks."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import threading
import uuid


def server(identifier, received, received_lock, address, response):
    sessions = {}
    sessions_lock = threading.Lock()

    class Peer(BaseHTTPRequestHandler):
        protocol_version = 'HTTP/1.1'

        def log_message(self, *args):
            pass

        def session(self):
            parts = self.path.split('?', 1)[0].strip('/').split('/')
            if len(parts) < 2 or parts[0] != 'transport':
                raise ValueError('Unexpected transport path')
            with sessions_lock:
                return sessions.setdefault(parts[1], {'event': threading.Event(), 'data': bytearray(), 'recorded': False})

        def do_GET(self):
            state = self.session()
            payload = b'\x00\x00' + response
            self.send_response(200)
            self.send_header('Content-Type', 'application/octet-stream')
            self.send_header('Content-Length', str(len(payload)))
            self.send_header('Connection', 'close')
            self.end_headers()
            self.wfile.flush()
            if state['event'].wait(10):
                self.wfile.write(payload)
                self.wfile.flush()
            self.close_connection = True

        def do_POST(self):
            state = self.session()
            self.connection.settimeout(10)
            if self.headers.get('Transfer-Encoding', '').lower() == 'chunked':
                data = bytearray()
                while True:
                    size = int(self.rfile.readline().split(b';')[0], 16)
                    if not size:
                        self.rfile.readline()
                        break
                    if len(data) + size > 1024 * 1024:
                        raise ValueError('Oversized upload')
                    data.extend(self.rfile.read(size))
                    if self.rfile.read(2) != b'\r\n':
                        raise ValueError('Invalid upload framing')
            else:
                size = int(self.headers.get('Content-Length', 0))
                if not 0 <= size <= 1024 * 1024:
                    raise ValueError('Oversized upload')
                data = self.rfile.read(size)
            with sessions_lock:
                state['data'].extend(data)
                raw = state['data']
                if len(raw) >= 23 and not state['recorded']:
                    offset = 18 + raw[17]
                    if len(raw) >= offset + 5 and raw[offset + 3] == 2:
                        length = raw[offset + 4]
                        if len(raw) >= offset + 5 + length:
                            record = {
                                'path': '/xhttp',
                                'authenticated': raw[0] == 0 and raw[1:17] == uuid.UUID(identifier).bytes,
                                'destination': raw[offset + 5:offset + 5 + length].decode(),
                                'port': int.from_bytes(raw[offset + 1:offset + 3], 'big'),
                            }
                            with received_lock:
                                received.append(record)
                            state['recorded'] = True
                            state['event'].set()
            self.send_response(200)
            self.send_header('Content-Length', '0')
            self.end_headers()

    return ThreadingHTTPServer(address, Peer)
