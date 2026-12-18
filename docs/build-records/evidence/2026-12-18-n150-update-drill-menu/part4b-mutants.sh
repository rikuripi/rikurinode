#!/bin/bash
# Re-run of part 4's survivor after its test was added; hand mutants of
# Drill.press (the QMP client), now under a stand-in monitor.
cd /home/hermes/wt/rikurinode-update-drill-menu || exit 1
S=/home/hermes/.hermes/skills/software-development/rikuri-verifier/scripts
export PYTHONDONTWRITEBYTECODE=1
rm -f image/drill/__pycache__/publish.cpython-*.pyc image/drill/__pycache__/vm_drill.cpython-*.pyc
P=(timeout 300 python3 -m unittest discover -s image/tests -p test_publish.py)
echo "baseline (publish): $("${P[@]}" >/dev/null 2>&1 && echo green || echo RED)"
bash "$S/mutate.sh" kind-unchecked-tag image/drill/publish.py '+ fixed_tag(t)
' '+ t
' -- "${P[@]}" 2>&1 | tail -1
V=image/drill/vm_drill.py
T=(timeout 300 python3 -m unittest discover -s image/tests -p test_vm_drill.py)
echo "baseline (vm drill): $("${T[@]}" >/dev/null 2>&1 && echo green || echo RED)"
vm() { bash "$S/mutate.sh" "$1" "$V" "$2" "$3" -- "${T[@]}" 2>&1 | tail -1; }
vm press-error-ignored  '                    if "error" in reply:
                        raise' '                    if False:
                        raise'
vm press-closed-ignored '                    if not line:
                        raise DrillFailure("QEMU' '                    if not line:
                        return
                        raise DrillFailure("QEMU'
vm press-no-caps        '            ask({"execute": "qmp_capabilities"})' '            pass'
# Not run, and why: skipping QEMU's greeting is equivalent (ask() skips every line without
# "return" or "error", the greeting included); returning on the first line of any kind leaves
# replies unread but cannot reorder keys (QMP runs commands in order), and no stand-in can see it
# without timing. Both are recorded in the Build Record.
