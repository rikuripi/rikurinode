#!/bin/bash
# Hand mutants of part 2: the image checker's update drill rules
# (image/check_image_root.py) and the claim screen's DRILL (console.rs,
# hostname.rs). One mutant per line; mutate.sh restores the file every time.
cd /home/hermes/wt/rikurinode-update-drill-menu || exit 1
S=/home/hermes/.hermes/skills/software-development/rikuri-verifier/scripts
export PYTHONDONTWRITEBYTECODE=1
rm -f image/__pycache__/check_image_root.cpython-*.pyc

F=image/check_image_root.py
P=(python3 -m unittest discover -s image/tests -p test_check_image_root.py)
echo "baseline (checker): $("${P[@]}" >/dev/null 2>&1 && echo green || echo RED)"
pm() { bash "$S/mutate.sh" "$1" "$F" "$2" "$3" -- "${P[@]}" 2>&1 | tail -1; }
pm whole-check-unwired   '+ check_update_drill(root)' ''
pm program-unchecked     'DRILL would start nothing")
    if problem:
        found.append(problem)' 'DRILL would start nothing")
    if problem:
        pass'
pm unit-unchecked        'found += _unit_found(root, DRILL_UNIT, DRILL_KEYS' 'found += [] or _unit_found(root, "x", {}'
pm no-upholds            'DRILL_DEPENDENCY_DIRS = (".wants", ".requires", ".upholds")' 'DRILL_DEPENDENCY_DIRS = (".wants", ".requires")'
pm no-requires           'DRILL_DEPENDENCY_DIRS = (".wants", ".requires", ".upholds")' 'DRILL_DEPENDENCY_DIRS = (".wants", ".upholds")'
pm wants-never-found     'and os.path.lexists(os.path.join(root, rel)):' 'and False:'
pm link-dir-silent       'if os.path.lexists(os.path.join(root, d)):
                found.append(' 'if False:
                found.append('
pm link-dir-followed     'if _lstat_in(root, d) is None or not os.path.isdir' 'if not os.path.isdir'
pm unit-dirs-one         'for d in SUBID_UNIT_DIRS:
        if _lstat_in(root, d) is None or' 'for d in SUBID_UNIT_DIRS[-1:]:
        if _lstat_in(root, d) is None or'
pm rule-unchecked        'found += _exact_lines(root, DRILL_RULE, DRILL_RULE_LINES' 'found += [] or _exact_lines(root, DRILL_RULE, ['
pm rule-override-none    'DRILL_RULE_OVERRIDES = ("etc/polkit-1/rules.d/50-rikuri-update-drill.rules",)' 'DRILL_RULE_OVERRIDES = ()'
pm rule-any-verb         "'            action.lookup(\"verb\") == \"start\" &&'," ''
pm unit-tty2             '"TTYPath": "/dev/tty1", "TTYReset": "yes", "TTYVHangup": "yes",
                            "TTYVTDisallocate"' '"TTYPath": None, "TTYReset": "yes", "TTYVHangup": "yes",
                            "TTYVTDisallocate"'
pm unit-no-conflicts     '"Conflicts": "rikuri-claim-screen.service",' '"Conflicts": None,'

# Rust: strict, so a compile error is not CAUGHT; a timeout is.
R=$(mktemp -d "${TMPDIR:-/tmp}/drill-rust.XXXX")
cat > "$R/strict.sh" <<'EOF'
#!/bin/bash
cd /home/hermes/wt/rikurinode-update-drill-menu/control-plane || exit 2
out=$(SAFE_RUN_ALLOW_NO_NAMESPACE=1 timeout 600 ../scripts/quality/safe-run.sh ../scripts/cargo.sh test --locked -p rikuri-control --lib --test console_join --test rename 2>&1)
code=$?
[ "$code" = 124 ] && exit 1
echo "$out" | grep -q "test result: FAILED" && exit 1
echo "$out" | grep -q "test result: ok" && exit 0
echo "COMPILE OR HARNESS ERROR (not a catch)" >&2; exit 0
EOF
chmod +x "$R/strict.sh"
echo "baseline (rust): $("$R/strict.sh" >/dev/null 2>&1 && echo green || echo RED)"
C=control-plane/crates/rikuri-control/src/console.rs
H=control-plane/crates/rikuri-control/src/hostname.rs
rmut() { bash "$S/mutate.sh" "$1" "$2" "$3" "$4" -- "$R/strict.sh" 2>&1 | tail -1; }
rmut drill-any-word       $C 'typed.trim().eq_ignore_ascii_case("drill")' 'typed.trim().starts_with("")'
rmut drill-no-trim        $C 'typed.trim().eq_ignore_ascii_case("drill")' 'typed.eq_ignore_ascii_case("drill")'
rmut drill-case-exact     $C 'typed.trim().eq_ignore_ascii_case("drill")' 'typed.trim() == "DRILL"'
rmut drill-identity-lost  $C '        && !identity_lost(dir)
        && node_key_lost(dir).is_none()' '        && node_key_lost(dir).is_none()'
rmut drill-node-key-lost  $C '        && !identity_lost(dir)
        && node_key_lost(dir).is_none()' '        && !identity_lost(dir)'
rmut drill-while-joining  $C 'if !joining && wants_drill(&self.dir, line)' 'if wants_drill(&self.dir, line)'
rmut drill-not-called     $C 'self.shown = on_drill((self.drill)());' 'self.shown = on_drill(Ok(()));'
rmut drill-ok-as-problem  $C 'Ok(()) => Shown::DrillStarted,' 'Ok(()) => Shown::DrillProblem(String::new()),'
rmut drill-why-hidden     $C '            let _ = writeln!(s, "  {why}");' ''
rmut drill-falls-through  $C '            self.shown = on_drill((self.drill)());
            return;' '            self.shown = on_drill((self.drill)());'
rmut call-mode            $H 'body.string("replace");' 'body.string("fail");'
rmut call-unit            $H 'body.string(DRILL_UNIT);' 'body.string("rikuri-claim-screen.service");'
rmut call-error-swallowed $H '.map_err(|e| format!("systemd did not start {DRILL_UNIT}: {e}"))' '.or(Ok(()))'
rmut call-uid-zero        $H 'call(socket, uid, start_update_drill_call(CALL_SERIAL), limit).await' 'call(socket, 0, start_update_drill_call(CALL_SERIAL), limit).await'
