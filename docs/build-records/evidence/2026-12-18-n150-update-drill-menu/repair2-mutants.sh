#!/bin/bash
# Repair 2: hand mutants of Drill.exit_seen (what the EXIT check reads in the VM).
cd /home/hermes/wt/rikurinode-update-drill-menu || exit 1
S=/home/hermes/.hermes/skills/software-development/rikuri-verifier/scripts
export PYTHONDONTWRITEBYTECODE=1
rm -f image/drill/__pycache__/vm_drill.cpython-*.pyc
V=image/drill/vm_drill.py
T=(timeout 300 python3 -m unittest discover -s image/tests -p test_vm_drill.py)
echo "baseline (vm drill): $("${T[@]}" >/dev/null 2>&1 && echo green || echo RED)"
vm() { bash "$S/mutate.sh" "$1" "$V" "$2" "$3" -- "${T[@]}" 2>&1 | tail -1; }
vm seen-is-active-drill 'show -p ActiveState --value rikuri-update-drill.service' 'is-active rikuri-update-drill.service'
vm seen-drill-is-claim  'show -p ActiveState --value rikuri-update-drill.service' 'show -p ActiveState --value rikuri-claim-screen.service'
vm seen-claim-is-drill  'show -p ActiveState --value rikuri-claim-screen.service' 'show -p ActiveState --value rikuri-update-drill.service'
vm seen-journal-other   'self.journal("-b -u rikuri-update-drill.service")]' 'self.journal("-b -u rikuri-claim-screen.service")]'
vm seen-no-screen       'return [self.vm(TTY1_TEXT, check=False) or "",' 'return ["",'
