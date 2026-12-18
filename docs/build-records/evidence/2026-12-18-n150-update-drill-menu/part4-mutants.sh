#!/bin/bash
# Hand mutants of part 4: image/drill/publish.py's drill-broken kind, and the
# workflow shape tests over .github/workflows/publish.yml.
cd /home/hermes/wt/rikurinode-update-drill-menu || exit 1
S=/home/hermes/.hermes/skills/software-development/rikuri-verifier/scripts
export PYTHONDONTWRITEBYTECODE=1
rm -f image/drill/__pycache__/publish.cpython-*.pyc

F=image/drill/publish.py
P=(python3 -m unittest discover -s image/tests -p test_publish.py)
echo "baseline (publish): $("${P[@]}" >/dev/null 2>&1 && echo green || echo RED)"
pm() { bash "$S/mutate.sh" "$1" "$F" "$2" "$3" -- "${P[@]}" 2>&1 | tail -1; }
pm kind-any            '    if kind not in KINDS:
        raise ValueError' '    if False:
        raise ValueError'
pm kind-prefix-always  '(BROKEN_PREFIX if kind == "drill-broken" else "")' 'BROKEN_PREFIX'
pm kind-prefix-never   '(BROKEN_PREFIX if kind == "drill-broken" else "")' '""'
pm kind-unchecked-tag  '+ fixed_tag(t)
' '+ t
'
pm published-any       'return BROKEN_PREFIX + fixed_tag(t[len(BROKEN_PREFIX):])' 'return t'
pm published-prefix-ci 'if t.startswith(BROKEN_PREFIX):' 'if t.lower().startswith(BROKEN_PREFIX):'
pm base-unchecked      '    if not LOCAL_IMAGE.match(base):
        raise' '    if False:
        raise'
pm base-anchor         '[A-Za-z0-9._-]*\Z")' '[A-Za-z0-9._-]*")'
pm main-tag-kind       'print(kind_tag(args.kind, tag(args.fedora, args.date, args.run)))' 'print(tag(args.fedora, args.date, args.run))'
pm main-kind-optional  'p.add_argument("--kind", required=True, choices=KINDS)' 'p.add_argument("--kind", default="release", choices=KINDS)'
pm sign-fixed-only     'IMAGE_REPO + ":" + published_tag(release_tag),' 'IMAGE_REPO + ":" + fixed_tag(release_tag),'
pm accepted-fixed-only 'IMAGE_REPO + ":" + published_tag(args.tag), args.authfile' 'IMAGE_REPO + ":" + fixed_tag(args.tag), args.authfile'

W=.github/workflows/publish.yml
T=(python3 -m unittest discover -s scripts/quality/tests -p test_workflows.py)
echo "baseline (workflows): $("${T[@]}" >/dev/null 2>&1 && echo green || echo RED)"
wm() { bash "$S/mutate.sh" "$1" "$W" "$2" "$3" -- "${T[@]}" 2>&1 | tail -1; }
wm iso-for-broken      "if: github.ref == 'refs/heads/main' && inputs.kind == 'release'" "if: github.ref == 'refs/heads/main'"
wm kind-inline         'tag --kind "$KIND"' "tag --kind \"\${{ inputs.kind }}\""
wm broken-always       "        if: inputs.kind == 'drill-broken'
" ''
wm broken-id-kept      '          sudo podman image inspect --format '"'"'{{.Id}}'"'"' "$IMAGE" > "$RUNNER_TEMP/built-id"
          echo "- made' '          echo "- made'
wm broken-context-repo '-f "$RUNNER_TEMP/broken/Containerfile" "$RUNNER_TEMP/broken"' '-f "$RUNNER_TEMP/broken/Containerfile" .'
wm second-input        '        default: release' '        default: release
      skip_drill:
        type: boolean'

# Re-runs of part 3's two survivors, after their tests were added.
V=image/drill/vm_drill.py
rm -f image/drill/__pycache__/vm_drill.cpython-*.pyc
T=(python3 -m unittest discover -s image/tests -p test_vm_drill.py)
vm() { bash "$S/mutate.sh" "$1" "$V" "$2" "$3" -- "${T[@]}" 2>&1 | tail -1; }
vm report-cause-prefix '("Why the node last restarted: %s " % cause) in text + " "' '("Why the node last restarted: %s" % cause) in text'
vm report-none-digest '    if not digest:
        return False' '    if not digest:
        digest = ""'
