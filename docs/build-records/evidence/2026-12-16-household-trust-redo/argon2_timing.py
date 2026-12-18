#!/usr/bin/env python3
"""Time argon2id on this machine at the costs the trust-model redo proposes (section 11 R1).

The owner runs it on the N150 from a Fedora live stick (docs/runbooks/n150-argon2-timing.md):
the installed node has no command line. It needs only python3 and the openssl command
(OpenSSL 3.2 or later has argon2id), both on Fedora's live image, and no root. It writes
no file and opens no disk.

Each derivation is one `openssl kdf ... ARGON2ID` process with the exact cost: memory,
passes, one lane, one thread. The probe prints its wall time and that process's own peak
memory (wait4's ru_maxrss). Its 32-byte output must equal the answer the control plane's
pinned crate (`argon2 =0.6.0`) gives for the same test word, salt and cost, computed on the
agent server: so the time shown is for exactly the derivation R1 proposes, not a lookalike.
Any failure or mismatch prints FAILED with the tool's own words, and the probe exits 1.

OpenSSL's code is not the crate's code: the record's evidence log gives the ratio of the
two measured on the agent server, by which the N150's figure for the node is estimated.
"""
import os
import platform
import shutil
import subprocess
import sys
import time

PASSWORD = "rikuri-argon2-timing-probe"     # a fixed test word, not a secret
SALT = "rikuri-probesalt"                    # 16 bytes
# (MiB, passes) -> the pinned crate's output for PASSWORD and SALT, one lane, 32 bytes
COSTS = [
    (256, 3, "aeeaba0914e2ce3bc494b7843a7b067c78ccbec9e54f4a0247dc4046d2f039c0"),
    (128, 3, "6b7afffbcfbd4a4a8f475208c88787ab48a73cb26458f2d2125733991c25373f"),
]
RUNS = 3


def fail(what, detail=b""):
    print("FAILED: " + what)
    for line in detail.decode(errors="replace").splitlines():
        print("  openssl: " + line)
    sys.exit(1)


def derive(mib, passes):
    """One argon2id derivation in its own process: (hex output, seconds, peak MiB)."""
    argv = ["openssl", "kdf", "-keylen", "32",
            "-kdfopt", "pass:" + PASSWORD, "-kdfopt", "salt:" + SALT,
            "-kdfopt", "iter:%d" % passes, "-kdfopt", "memcost:%d" % (mib * 1024),
            "-kdfopt", "lanes:1", "-kdfopt", "threads:1", "ARGON2ID"]
    start = time.monotonic()
    p = subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    out = p.stdout.read() if p.stdout else b""    # a line or two each: no pipe fills up
    err = p.stderr.read() if p.stderr else b""
    _, status, usage = os.wait4(p.pid, 0)         # wait4: this one process's own peak memory
    seconds = time.monotonic() - start
    p.returncode = os.waitstatus_to_exitcode(status)
    if p.returncode != 0:
        fail("openssl kdf ARGON2ID exited %d" % p.returncode, err)
    peak = usage.ru_maxrss / 1024.0                  # ru_maxrss is in KiB on Linux
    return out.decode(errors="replace").strip().replace(":", "").lower(), seconds, peak


def machine():
    model = "unknown"
    with open("/proc/cpuinfo") as f:
        for line in f:
            if line.startswith("model name"):
                model = line.split(":", 1)[1].strip()
                break
    mem = "unknown"
    with open("/proc/meminfo") as f:
        for line in f:
            if line.startswith("MemTotal:"):
                mem = "%.1f GiB" % (int(line.split()[1]) / 1048576.0)
    return model, mem


def main():
    if shutil.which("openssl") is None:
        fail("the openssl command is not on this system (a Fedora live stick has it)")
    version = subprocess.run(["openssl", "version"], stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False)
    model, mem = machine()
    print("argon2id timing probe (Rikuri trust-model redo, section 11 R1)")
    print("cpu: %s; cpus: %d; memory: %s" % (model, os.cpu_count() or 0, mem))
    print("kernel: %s; %s" % (platform.release(), version.stdout.decode(errors="replace").strip()))
    for mib, passes, expected in COSTS:
        print("argon2id %d MiB, %d passes, 1 lane, 1 thread:" % (mib, passes))
        times = []
        for n in range(1, RUNS + 1):
            got, seconds, peak = derive(mib, passes)
            if got != expected:
                fail("the output %s is not the pinned crate's %s for this cost" % (got, expected))
            times.append(seconds)
            print("  derivation %d: %.3f s, peak memory %.0f MiB, output as the crate's"
                  % (n, seconds, peak))
        print("  best %.3f s, slowest %.3f s" % (min(times), max(times)))
    print("done: send every line above back")


if __name__ == "__main__":
    main()
