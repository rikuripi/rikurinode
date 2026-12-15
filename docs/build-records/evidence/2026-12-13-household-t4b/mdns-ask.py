#!/usr/bin/env python3
"""Ask rikuri.local A by multicast from an ephemeral port (a legacy unicast
query, RFC 6762 §6.7) and print each answer's source and address. dig drops
answers whose source is not the group address, so this reads them itself."""
import socket
import struct
import sys

q = struct.pack(">HHHHHH", 0x1234, 0, 1, 0, 0, 0)
for label in ("rikuri", "local"):
    q += bytes([len(label)]) + label.encode()
q += b"\x00" + struct.pack(">HH", 1, 1)
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, 255)
s.settimeout(float(sys.argv[1]) if len(sys.argv) > 1 else 2.0)
s.sendto(q, ("224.0.0.251", 5353))
got = False
try:
    while True:
        data, src = s.recvfrom(9000)
        an = struct.unpack(">H", data[6:8])[0]
        if data[:2] == b"\x12\x34" and an >= 1 and len(data) >= 4:
            print(f"answer from {src[0]}: rikuri.local A {socket.inet_ntoa(data[-4:])}")
            got = True
except socket.timeout:
    pass
if not got:
    print("no answer for rikuri.local")
