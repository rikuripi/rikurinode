#!/usr/bin/env python3
# The same planted defects against the properties as they were at the
# reviewed head (fcef93a), to show the repair's strengthening was needed.
import os, subprocess, sys

WT = "/home/hermes/wt/rikurinode-proptest"
PROPS = "control-plane/crates/rikuri-control/src/properties"
pairs = {"N1": "names.rs", "N2": "names.rs", "J1": "http.rs"}
env = dict(os.environ, OUT="/home/hermes/.hermes/cache/scratch/proptest-mutants-old.jsonl")
for mid, fname in pairs.items():
    path = f"{WT}/{PROPS}/{fname}"
    now = open(path).read()
    old = subprocess.run(["git", "show", f"fcef93a:{PROPS}/{fname}"], cwd=WT,
                         capture_output=True, text=True, check=True).stdout
    try:
        open(path, "w").write(old)
        subprocess.run([sys.executable, "/home/hermes/.hermes/cache/scratch/proptest-mutants.py", mid],
                       env=env, check=False)
    finally:
        open(path, "w").write(now)
    print(mid, "property file restored:", open(path).read() == now, flush=True)
