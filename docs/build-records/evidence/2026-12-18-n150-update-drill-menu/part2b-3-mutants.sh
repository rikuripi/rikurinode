#!/bin/bash
# Re-runs of part 2's surviving or invalid mutants after their tests were added,
# and hand mutants of part 3's VM drill helpers (image/drill/vm_drill.py).
cd /home/hermes/wt/rikurinode-update-drill-menu || exit 1
S=/home/hermes/.hermes/skills/software-development/rikuri-verifier/scripts
export PYTHONDONTWRITEBYTECODE=1
rm -f image/__pycache__/check_image_root.cpython-*.pyc image/drill/__pycache__/vm_drill.cpython-*.pyc

F=image/check_image_root.py
P=(python3 -m unittest discover -s image/tests -p test_check_image_root.py)
echo "baseline (checker): $("${P[@]}" >/dev/null 2>&1 && echo green || echo RED)"
pm() { bash "$S/mutate.sh" "$1" "$F" "$2" "$3" -- "${P[@]}" 2>&1 | tail -1; }
# The first run's link-dir-followed mutated the same text in check_mdns_links (line 921),
# the first match: invalid. With the drill's own context:
pm link-dir-followed '    for d in SUBID_UNIT_DIRS:
        if _lstat_in(root, d) is None or not os.path.isdir(os.path.join(root, d)):
            if os.path.lexists(os.path.join(root, d)):
                found.append("%s: a link or not a folder on the way; this check cannot see whether it starts "' '    for d in SUBID_UNIT_DIRS:
        if not os.path.isdir(os.path.join(root, d)):
            if os.path.lexists(os.path.join(root, d)):
                found.append("%s: a link or not a folder on the way; this check cannot see whether it starts "'
pm unit-no-conflicts '"Conflicts": "rikuri-claim-screen.service",' '"Conflicts": None,'

V=image/drill/vm_drill.py
T=(python3 -m unittest discover -s image/tests -p test_vm_drill.py)
echo "baseline (vm drill): $("${T[@]}" >/dev/null 2>&1 && echo green || echo RED)"
vm() { bash "$S/mutate.sh" "$1" "$V" "$2" "$3" -- "${T[@]}" 2>&1 | tail -1; }
vm qmp-not-passed     'console=console, qmp=self.qmp), sudo=True)' 'console=console), sudo=True)'
vm qmp-not-chowned    '        self.run(["chown", str(os.getuid()), self.qmp], sudo=True)   # QEMU runs as root' ''
vm qmp-wait           '["-qmp", "unix:%s,server=on,wait=off" % qmp]' '["-qmp", "unix:%s,server=on" % qmp]'
vm keys-no-shift      'keys.append(["shift", c.lower()])' 'keys.append([c.lower()])'
vm keys-drop-unknown  'raise DrillFailure("no key for %r on the VM' 'continue  # ("no key for %r on the VM'
vm keys-non-ascii     'elif c.isascii() and (c.islower() or c.isdigit()):' 'elif c.islower() or c.isdigit():'
vm keys-dot           'QMP_KEYS = {".": ["dot"],' 'QMP_KEYS = {".": ["period"],'
vm report-no-menu     '"UPDATE DRILL (stage 1)" in text and' 'True and'
vm report-no-cause    '("Why the node last restarted: %s " % cause) in text + " "' 'True'
vm report-cause-prefix '("Why the node last restarted: %s " % cause) in text + " "' '("Why the node last restarted: %s" % cause) in text'
vm report-no-digest   're.search(r"booted: \S+ \(%s\)" % re.escape(digest[:19]), text) is not None' 'True'
vm report-any-line    're.search(r"booted: \S+ \(%s\)"' 're.search(r": \S+ \(%s\)"'
vm report-none-digest '    if not digest:
        return False' '    if not digest:
        digest = ""'
vm expected-dropped   '"the update drill'"'"'s menu shows the recorded cause and the booted image"})' '"case 5, a signed update staged"})'

# Rust: strict, so a compile error is not CAUGHT; a timeout is.
R=$(mktemp -d "${TMPDIR:-/tmp}/drill-rust.XXXX")
cat > "$R/strict.sh" <<'EOF'
#!/bin/bash
cd /home/hermes/wt/rikurinode-update-drill-menu/control-plane || exit 2
out=$(SAFE_RUN_ALLOW_NO_NAMESPACE=1 timeout 600 ../scripts/quality/safe-run.sh ../scripts/cargo.sh test --locked -p rikuri-control --test rename 2>&1)
code=$?
[ "$code" = 124 ] && exit 1
echo "$out" | grep -q "test result: FAILED" && exit 1
echo "$out" | grep -q "test result: ok" && exit 0
echo "COMPILE OR HARNESS ERROR (not a catch)" >&2; exit 0
EOF
chmod +x "$R/strict.sh"
echo "baseline (rust): $("$R/strict.sh" >/dev/null 2>&1 && echo green || echo RED)"
bash "$S/mutate.sh" call-uid-zero control-plane/crates/rikuri-control/src/hostname.rs \
  'call(socket, uid, start_update_drill_call(CALL_SERIAL), limit).await' \
  'call(socket, 0, start_update_drill_call(CALL_SERIAL), limit).await' -- "$R/strict.sh" 2>&1 | tail -1
