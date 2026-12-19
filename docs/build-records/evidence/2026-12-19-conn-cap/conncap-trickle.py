#!/usr/bin/env python3
"""#232 harness (after the gpt red-team H4): N TLS connections from one
loopback address, each sending whole POST /api/session headers with
Content-Length: 4000 and one body byte; report when the server closes them."""
import socket
import ssl
import sys
import time

port, n, limit = int(sys.argv[1]), int(sys.argv[2]), float(sys.argv[3])
spread = int(sys.argv[4]) if len(sys.argv) > 4 else 1
ctx = ssl.create_default_context()
ctx.check_hostname = False
ctx.verify_mode = ssl.CERT_NONE  # availability only; the CA is not the point here
conns = []
start = time.monotonic()
for i in range(n):
    raw = socket.socket()
    raw.bind((f"127.0.0.{20 + i % spread}", 0))
    raw.connect(("127.0.0.1", port))
    tls = ctx.wrap_socket(raw, server_hostname="localhost")
    tls.sendall(b"POST /api/session HTTP/1.1\r\nHost: localhost\r\nOrigin: https://localhost\r\n"
                b"Content-Type: application/json\r\nContent-Length: 4000\r\n\r\n{")
    tls.settimeout(0.05)
    conns.append(tls)
print(f"trickle: {len(conns)} connections sent headers and 1 of 4000 body bytes", flush=True)
open_ = set(range(len(conns)))
closed_at = {}
while open_ and time.monotonic() - start < limit:
    for i in list(open_):
        try:
            data = conns[i].recv(4096)
            if data == b"" or data:
                # an answer or EOF: the server is done with it
                closed_at[i] = time.monotonic() - start
                open_.discard(i)
        except (socket.timeout, ssl.SSLWantReadError):
            pass
        except OSError:
            closed_at[i] = time.monotonic() - start
            open_.discard(i)
    time.sleep(0.2)
times = sorted(closed_at.values())
if times:
    print(f"trickle: {len(times)} answered or closed, first at {times[0]:.1f} s, last at {times[-1]:.1f} s", flush=True)
print(f"trickle: still open after {limit:.0f} s: {len(open_)}", flush=True)
