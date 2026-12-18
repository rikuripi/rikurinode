#!/bin/bash
# Repair 1 (verifier r1 I1): hand mutants of drill_left, the check that the
# owner's EXIT brought the claim screen back.
cd /home/hermes/wt/rikurinode-update-drill-menu || exit 1
S=/home/hermes/.hermes/skills/software-development/rikuri-verifier/scripts
export PYTHONDONTWRITEBYTECODE=1
rm -f image/drill/__pycache__/vm_drill.cpython-*.pyc
V=image/drill/vm_drill.py
T=(timeout 300 python3 -m unittest discover -s image/tests -p test_vm_drill.py)
echo "baseline (vm drill): $("${T[@]}" >/dev/null 2>&1 && echo green || echo RED)"
vm() { bash "$S/mutate.sh" "$1" "$V" "$2" "$3" -- "${T[@]}" 2>&1 | tail -1; }
vm left-no-claim-text   'return ("Rikuri Node" in text and' 'return (True and'
vm left-menu-allowed    'and "UPDATE DRILL" not in text' 'and True'
vm left-drill-any-state 'drill_state.strip() == "inactive"' 'drill_state.strip() != "active"'
vm left-drill-no-strip  'drill_state.strip() == "inactive"' 'drill_state == "inactive"'
vm left-claim-any-state 'claim_state.strip() == "active"' 'claim_state.strip() != "inactive"'
vm left-claim-no-strip  'claim_state.strip() == "active"' 'claim_state == "active"'
vm left-no-journal      'and "update-drill: left the drill; nothing changed" in (journal or ""))' 'and True)'
vm left-loose-journal   '"update-drill: left the drill; nothing changed" in' '"update-drill:" in'
vm left-or              'and "UPDATE DRILL" not in text
            and drill_state' 'or "UPDATE DRILL" not in text
            and drill_state'
vm exit-not-expected    '"the update drill'"'"'s EXIT brings the claim screen back"})' '})'
