#!/usr/bin/env python3
"""#232 harness (after the red-team's hold.py): open N silent TCP connections
to HOST:PORT from loopback source addresses 127.0.0.<first>..<first+spread-1>,
hold them HOLD seconds, then report how many the server closed at once."""
import socket
import sys
import time

host, port, n, first, spread, hold = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4]), int(sys.argv[5]), float(sys.argv[6])
socks, failed = [], 0
for i in range(n):
    s = socket.socket()
    s.bind((f"127.0.0.{first + i % spread}", 0))
    s.settimeout(2)
    try:
        s.connect((host, port))
        socks.append(s)
    except OSError:
        failed += 1
        s.close()
print(f"hold: connected {len(socks)} of {n} from {spread} addresses (connect failed: {failed})", flush=True)
time.sleep(1.0)
closed = 0
for s in socks:
    s.setblocking(False)
    try:
        if s.recv(1) == b"":
            closed += 1
    except BlockingIOError:
        pass
    except OSError:
        closed += 1
print(f"hold: closed by the server within 1 s: {closed}; still open: {len(socks) - closed}", flush=True)
time.sleep(hold)
for s in socks:
    s.close()
print("hold: released", flush=True)
