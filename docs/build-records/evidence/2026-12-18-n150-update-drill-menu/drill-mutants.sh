#!/bin/bash
# Hand mutants of image/rootfs/usr/libexec/rikuri/update-drill (part 1).
cd /home/hermes/wt/rikurinode-update-drill-menu || exit 1
S=/home/hermes/.hermes/skills/software-development/rikuri-verifier/scripts
F=image/rootfs/usr/libexec/rikuri/update-drill
export PYTHONDONTWRITEBYTECODE=1
T=(python3 -m unittest discover -s image/tests -p test_update_drill.py)
mut() { bash "$S/mutate.sh" "$1" "$F" "$2" "$3" -- "${T[@]}" 2>&1 | tail -1; }
mut tag-colon         '[A-Za-z0-9._-]{0,127}\Z' '[A-Za-z0-9._:/-]{0,127}\Z'
mut tag-len           '{0,127}\Z' '{0,128}\Z'
mut tag-anchor        '{0,127}\Z")' '{0,127}")'
mut tag-first         'r"[A-Za-z0-9_][' 'r"[A-Za-z0-9_.-]['
mut no-strip          'tag = typed.strip()' 'tag = typed'
mut plan-repo         'if case not in CASES or image_ref(ref[len(REPO) + 1:]) != ref:' 'if case not in CASES:'
mut plan-repo-prefix  'image_ref(ref[len(REPO) + 1:]) != ref:' 'image_ref(ref[len(REPO) + 1:]) is None:'
mut plan-broken-eq    'if (case == "BROKEN") != ref' 'if (case == "BROKEN") and not ref'
mut plan-order        'return [switch, ("write", FINALIZE_DROPIN, FINALIZE_HOLDS), RELOAD, REBOOT]' 'return [("write", FINALIZE_DROPIN, FINALIZE_HOLDS), switch, RELOAD, REBOOT]'
mut plan-no-reload    'GREENBOOT_HOLDS), RELOAD, REBOOT]' 'GREENBOOT_HOLDS), REBOOT]'
mut fail-swap         'return [switch, ("write", FINALIZE_DROPIN, FINALIZE_FAILS), RELOAD, REBOOT]' 'return [switch, ("write", FINALIZE_DROPIN, FINALIZE_HOLDS), RELOAD, REBOOT]'
mut step-done-guard   'if state in (DONE, LEFT):' 'if state in (LEFT,):'
mut step-exit         'if word == "EXIT":' 'if word.upper() == "EXIT":'
mut step-start-word   'if state[0] == "confirm" and word == "START":' 'if state[0] == "confirm" and word.upper() == "START":'
mut step-confirm-any  'if state[0] == "confirm" and word == "START":' 'if state[0] == "confirm":'
mut step-name-plan    'if not plan(case, ref):' 'if False:'
mut allowed-run-any   'if argv in (RELOAD[1], REBOOT[1]):' 'if True:'
mut allowed-write-any 'and action[2] in writes.get(action[1], ())' 'and action[1] in writes'
mut allowed-repo      'and image_ref(argv[2][len(REPO) + 1:]) == argv[2]' 'and image_ref(argv[2][len(REPO) + 1:]) is not None'
mut exec-prescan      'return "refused: %r is not on the drill' 'continue  # "refused: %r is not on the drill'
mut exec-ignore-code  'if code != 0:' 'if code == 99:'
mut exec-write-err    'return "writing %s failed: %s" % (action[1], e)' 'continue'
mut hold-other-boot   'if recorded and recorded != boot:' 'if recorded == "x-never":'
mut hold-no-record    'write_file(flag, boot + "\n")' 'pass'
mut hold-giveup-ge    'if now() - start >= wait_s:' 'if now() - start > wait_s:'
mut hold-giveup-keep  '            _remove(flag)
            _remove(dropin)
            cue("\n  The power cut did not' '            _remove(dropin)
            cue("\n  The power cut did not'
mut hold-release-dropin '            _remove(dropin)
            return "released"' '            return "released"'
mut holdmain-raise    'log("hold failed, the boot continues: %r" % (e,))' 'raise'
mut report-cause      'lines.append("  Why the node last restarted: %s" % cause)' 'lines.append("  Why the node last restarted")'
mut report-digest     'digest[:19]' 'digest[:12]'
mut report-staged     '"  staged:   " + _image(status.get("staged"))' '"  staged:   " + _image(status.get("booted"))'
