#!/usr/bin/env python3
"""Another device claims rikuri.local for 10.9.0.9: one mDNS response to the
group, sent from this namespace (the door run's stand-in for a foreign
holder). Household task 4, verifier r1 I1 of #223."""
import socket

packet = bytes([0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0])
packet += b"\x06rikuri\x05local\x00"
packet += bytes([0, 1, 0x80, 1, 0, 0, 0, 120, 0, 4, 10, 9, 0, 9])
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, 255)
s.sendto(packet, ("224.0.0.251", 5353))
print("sent: rikuri.local A 10.9.0.9")
