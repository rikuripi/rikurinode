#!/usr/bin/env python3
"""Disposable experiment code (household task 4, plan P8, option B). Not production.

A one-name mDNS responder for `rikuri.local`, A records only, written to answer
one question: can a second responder share UDP 5353 with systemd-resolved
(MulticastDNS=yes) and answer for a name resolved does not publish?

Subcommands:
  respond <ip> <ifaddr>   probe (RFC 6762 §8.1: three probes 250 ms apart),
                          withdraw on any answer (never rename), announce twice,
                          then answer queries; a goodbye (TTL 0) on SIGTERM.
  query <name> <ifaddr> [--legacy|--mdns|--unicast <ip>]
                          send one query, print every answer seen for 2 s.
  listen <ifaddr> <secs>  print every A record seen on the group.
  claim <ip> <ifaddr>     answer for rikuri.local at once, without probing
                          (a foreign responder that already holds the name).
"""
import os
import signal
import socket
import struct
import sys
import time

GROUP, PORT, NAME = "224.0.0.251", 5353, "rikuri.local"
MAX_PACKET = 9000  # RFC 6762 §17


def log(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


def enc_name(name):
    out = b""
    for label in name.rstrip(".").split("."):
        out += bytes([len(label)]) + label.encode()
    return out + b"\0"


def dec_name(buf, off):
    labels, jumps, end = [], 0, None
    while True:
        if off >= len(buf):
            raise ValueError("name runs past the packet")
        n = buf[off]
        if n & 0xC0 == 0xC0:
            if off + 1 >= len(buf) or jumps > 16:
                raise ValueError("bad pointer")
            if end is None:
                end = off + 2
            off = ((n & 0x3F) << 8) | buf[off + 1]
            jumps += 1
            continue
        if n == 0:
            return ".".join(labels).lower(), (end if end is not None else off + 1)
        labels.append(buf[off + 1: off + 1 + n].decode("ascii", "replace"))
        off += 1 + n


def parse(buf):
    if len(buf) < 12 or len(buf) > MAX_PACKET:
        raise ValueError("size")
    qid, flags, qd, an, ns, ar = struct.unpack("!6H", buf[:12])
    off, qs, rrs = 12, [], []
    for _ in range(qd):
        name, off = dec_name(buf, off)
        qt, qc = struct.unpack("!HH", buf[off: off + 4])
        off += 4
        qs.append((name, qt, qc))
    for _ in range(an + ns + ar):
        name, off = dec_name(buf, off)
        t, c, ttl, ln = struct.unpack("!HHIH", buf[off: off + 10])
        off += 10
        rrs.append((name, t, c, ttl, buf[off: off + ln]))
        off += ln
    return qid, flags, qs, rrs


def a_record(ip, ttl, flush=True):
    return enc_name(NAME) + struct.pack("!HHIH", 1, (0x8001 if flush else 1), ttl, 4) + socket.inet_aton(ip)


def sock(ifaddr, bind_port=PORT, join=True):
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    # PROTO_BIND=group binds the group address, so datagrams sent unicast to
    # the node's own address at port 5353 still reach resolved (the kernel
    # gives a unicast datagram to one socket only; it gives a multicast one
    # to every socket that matches). Linux sends from such a socket with a
    # routed source address (inet_bind clears the multicast source).
    host = GROUP if (join and bind_port == PORT and os.environ.get("PROTO_BIND") == "group") else "0.0.0.0"
    s.bind((host, bind_port))
    if join:
        s.setsockopt(socket.IPPROTO_IP, socket.IP_ADD_MEMBERSHIP, socket.inet_aton(GROUP) + socket.inet_aton(ifaddr))
    s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_IF, socket.inet_aton(ifaddr))
    s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, 255)
    return s


def answers_for_name(rrs):
    return [r for r in rrs if r[0] == NAME and r[1] in (1, 255)]


def respond(ip, ifaddr, probe=True):
    s = sock(ifaddr)
    log("bound %s:%d with SO_REUSEADDR" % s.getsockname(), "(PROTO_BIND=%s)," % os.environ.get("PROTO_BIND", "any"), "joined", GROUP, "on", ifaddr)
    if probe:
        q = struct.pack("!6H", 0, 0, 1, 0, 1, 0) + enc_name(NAME) + struct.pack("!HH", 255, 0x8001) + a_record(ip, 120, flush=False)
        deadline = None
        for i in range(3):
            s.sendto(q, (GROUP, PORT))
            log("probe", i + 1, "sent")
            deadline = time.time() + 0.25
            while time.time() < deadline:
                s.settimeout(max(0.01, deadline - time.time()))
                try:
                    buf, src = s.recvfrom(MAX_PACKET)
                except socket.timeout:
                    break
                try:
                    _, flags, _, rrs = parse(buf)
                except ValueError:
                    continue
                if flags & 0x8000 and src[0] != ip and answers_for_name(rrs):
                    log("CONFLICT: %s answered for %s while probing; withdrawing, not renaming" % (src[0], NAME))
                    sys.exit(3)
    for i in range(2):
        s.sendto(struct.pack("!6H", 0, 0x8400, 0, 1, 0, 0) + a_record(ip, 120), (GROUP, PORT))
        log("announced", NAME, "->", ip)
        time.sleep(1 if i == 0 else 0)

    def goodbye(*_):
        s.sendto(struct.pack("!6H", 0, 0x8400, 0, 1, 0, 0) + a_record(ip, 0), (GROUP, PORT))
        log("goodbye sent (TTL 0)")
        sys.exit(0)

    signal.signal(signal.SIGTERM, goodbye)
    s.settimeout(None)
    while True:
        buf, src = s.recvfrom(MAX_PACKET)
        try:
            qid, flags, qs, rrs = parse(buf)
        except (ValueError, struct.error) as e:
            log("dropped malformed packet from", src, e)
            continue
        if flags & 0x8000:
            if src[0] != ip and answers_for_name(rrs):
                log("CONFLICT: %s also answers for %s; withdrawing, not renaming" % (src[0], NAME))
                sys.exit(3)
            continue
        for name, qt, qc in qs:
            if name != NAME or qt not in (1, 255):
                continue
            if src[1] != PORT:  # legacy unicast (RFC 6762 §6.7): reply to the sender, echo the question
                pkt = struct.pack("!6H", qid, 0x8400, 1, 1, 0, 0) + enc_name(NAME) + struct.pack("!HH", qt, 1) + a_record(ip, 10, flush=False)
                s.sendto(pkt, src)
                log("answered legacy unicast query from", src)
            else:
                s.sendto(struct.pack("!6H", 0, 0x8400, 0, 1, 0, 0) + a_record(ip, 120), (GROUP, PORT))
                log("answered mDNS query from", src, "(multicast)")


def query(name, ifaddr, mode="--legacy", target=None):
    if mode == "--mdns":
        s = sock(ifaddr)
    else:
        s = sock(ifaddr, bind_port=0, join=False)
    dest = (target, PORT) if mode == "--unicast" else (GROUP, PORT)
    s.sendto(struct.pack("!6H", 0x1234, 0, 1, 0, 0, 0) + enc_name(name) + struct.pack("!HH", 1, 1), dest)
    log("query", name, "A", mode, "to", dest)
    end = time.time() + 2
    seen = 0
    while time.time() < end:
        s.settimeout(max(0.01, end - time.time()))
        try:
            buf, src = s.recvfrom(MAX_PACKET)
        except socket.timeout:
            break
        try:
            _, flags, _, rrs = parse(buf)
        except (ValueError, struct.error):
            continue
        for r in rrs:
            if flags & 0x8000 and r[0] == name.lower() and r[1] == 1:
                log("ANSWER from %s: %s A %s ttl %d" % (src[0], r[0], socket.inet_ntoa(r[4]), r[3]))
                seen += 1
    log("answers:", seen)
    sys.exit(0 if seen else 1)


def listen(ifaddr, secs):
    s = sock(ifaddr)
    end = time.time() + float(secs)
    while time.time() < end:
        s.settimeout(max(0.01, end - time.time()))
        try:
            buf, src = s.recvfrom(MAX_PACKET)
        except socket.timeout:
            break
        try:
            _, flags, _, rrs = parse(buf)
        except (ValueError, struct.error):
            continue
        for r in rrs:
            if flags & 0x8000 and r[1] == 1:
                log("SEEN from %s: %s A %s ttl %d" % (src[0], r[0], socket.inet_ntoa(r[4]), r[3]))


if __name__ == "__main__":
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "respond":
        respond(args[0], args[1])
    elif cmd == "claim":
        respond(args[0], args[1], probe=False)
    elif cmd == "query":
        query(args[0], args[1], *(args[2:] or ["--legacy"]))
    elif cmd == "listen":
        listen(args[0], args[1])
