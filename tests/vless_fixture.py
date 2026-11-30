"""A bounded TCP VLESS peer that records only destination and authentication status."""
import socketserver
import uuid


def server(identifier, received, received_lock, address, response):
    class Peer(socketserver.StreamRequestHandler):
        def handle(self):
            self.connection.settimeout(10)

            def read(size):
                value = self.rfile.read(size)
                if len(value) != size:
                    raise ValueError('Incomplete VLESS header')
                return value

            version = read(1)
            user = read(16)
            read(read(1)[0])
            command = read(1)
            port = int.from_bytes(read(2), 'big')
            if read(1) != b'\x02':
                raise ValueError('Expected a domain destination')
            host = read(read(1)[0]).decode()
            with received_lock:
                received.append({'path': '/vless', 'authenticated': version == b'\x00' and user == uuid.UUID(identifier).bytes,
                                 'destination': host, 'port': port})
            if command != b'\x01':
                raise ValueError('Expected TCP')
            first = read(1)
            if first == b'\x16':
                # Consume a complete inner TLS ClientHello before refusing its handshake.
                header = first + read(4)
                read(int.from_bytes(header[3:5], 'big'))
            else:
                headers = bytearray(first)
                while not headers.endswith(b'\r\n\r\n'):
                    if len(headers) > 65536:
                        raise ValueError('Oversized inner request')
                    headers.extend(read(1))
            self.wfile.write(b'\x00\x00' + response)
            self.wfile.flush()

    class Server(socketserver.ThreadingTCPServer):
        daemon_threads = True

        @property
        def server_port(self):
            return self.server_address[1]

    return Server(address, Peer)
