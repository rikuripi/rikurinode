#!/usr/bin/env python3
"""The debt ratchet: counts of known debt forms in tracked files, held to
committed floors (BUILD-PROCEDURE.md "Phase 0"; lessons register TEST-04,
port 20: "debt counters with locked floors ... re-baseline from zero").

Each counter is a pattern over a set of git-tracked files. The gate fails when
  - a count is above its floor: new debt, every hit is listed by file and line;
  - a count is below its floor: the debt fell, so the floor must fall with it
    in scripts/quality/debt-ratchet.json (floors only move to HEAD's counts);
  - with --base REV, a floor is above the floor in the commit where HEAD left
    REV (git merge-base): a floor only falls, so new debt cannot come in with
    a raised floor in the same change (the gate passes --base origin/main);
  - a counter's files are none: a scan that guards nothing is a failure;
  - the floors file names a counter this script does not know, or misses one.

The patterns live here, not in the floors file, so that editing a floor cannot
quietly change what is counted. Raising a floor fails the gate; admitting new
debt is the owner's decision.

Blind spots (what a counter does not see), kept beside the counters:
  - every counter reads text line by line: a form split across lines, built
    from strings at run time, or reached through an alias is not counted;
  - docs/ is not scanned (evidence there is a frozen record, not code), nor
    are this script and its test, which spell every pattern;
  - python_shell_calls sees `shell=True`, `os.system(` and `os.popen(`, not
    `subprocess` given ["sh", "-c", ...]; Rust process spawning is banned by
    clippy (control-plane/clippy.toml), not counted here;
  - rust_lint_allows counts #[allow]/#[expect] attributes, not
    `-A` flags given to cargo (the gate passes none) or lint tables in
    Cargo.toml (reviewed as code);
  - ts_any sees `: any`, `as any` and `<any>`, not an `any` reached through a
    type alias or an untyped import.

Record: docs/build-records/2026-12-07-b0-3-debt-ratchet.md
Run: python3 scripts/quality/debt_ratchet.py [--counts] [repo]
"""
import fnmatch
import json
import os
import re
import subprocess
import sys

FLOORS = "scripts/quality/debt-ratchet.json"
SELF = ("scripts/quality/debt_ratchet.py", "scripts/quality/tests/test_debt_ratchet.py")
EXCLUDED_DIRS = ("docs/",)

RS = ("*.rs",)
PY = ("*.py",)
UI = ("ui/*.ts", "ui/*.svelte")
SHELL = ("*.sh", "scripts/quality/hooks/*", ".github/workflows/*.yml")
CODE = RS + PY + UI + SHELL

# name: (what it is, regular expression, file globs)
COUNTERS = {
    "rust_lint_allows": (
        "#[allow(...)] or #[expect(...)] silencing a lint in Rust",
        r"#!?\[\s*(allow|expect)\s*\(", RS),
    "rust_ignored_tests": (
        "#[ignore] on a Rust test: it no longer runs in the gate",
        r"#\[\s*ignore\b", RS),
    "python_test_skips": (
        "a skipped Python test (unittest.skip*, skipTest, pytest.mark.skip)",
        r"\bunittest\.skip|\bskipTest\(|\bpytest\.mark\.skip", PY),
    "python_noqa": (
        "a `# noqa` silencing a Python lint",
        r"#\s*noqa\b", PY),
    "python_shell_calls": (
        "a Python call through a shell (shell=True, os.system, os.popen)",
        r"\bshell\s*=\s*True\b|\bos\.system\(|\bos\.popen\(", PY),
    "ts_suppressions": (
        "a TypeScript or lint suppression in the setup pages",
        r"@ts-ignore|@ts-expect-error|@ts-nocheck|eslint-disable", UI),
    "ts_any": (
        "an explicit `any` type in the setup pages",
        r":\s*any\b|\bas\s+any\b|<any>", UI),
    "ui_test_skips": (
        "a skipped or focused render test (test/describe .skip/.only/.fixme)",
        r"\b(test|describe)\.(skip|only|fixme)\b", ("ui/*.ts",)),
    "shellcheck_disables": (
        "a `shellcheck disable=` silencing shell lint",
        r"shellcheck\s+disable=", SHELL),
    "todo_markers": (
        "a TODO, FIXME, XXX or HACK marker in code",
        r"\b(TODO|FIXME|XXX|HACK)\b", CODE),
}


def tracked(repo):
    out = subprocess.run(["git", "-C", repo, "ls-files", "-z"], check=True,
                         capture_output=True).stdout
    return [p for p in out.decode("utf-8", "surrogateescape").split("\0") if p]


def in_scope(path, globs):
    if path in SELF or path.startswith(EXCLUDED_DIRS):
        return False
    # fnmatch's * crosses "/": "*.rs" is every .rs file, "ui/*.ts" every .ts under ui/.
    return any(fnmatch.fnmatchcase(path, g) for g in globs)


def scan(repo, files):
    """{counter: (number of files scanned, [(path, line number, text)])}"""
    result = {}
    for name, (_, pattern, globs) in COUNTERS.items():
        rx = re.compile(pattern)
        scope = [p for p in files if in_scope(p, globs)]
        hits = []
        for path in scope:
            full = os.path.join(repo, path)
            if os.path.islink(full) or not os.path.isfile(full):
                continue
            with open(full, encoding="utf-8", errors="replace") as fh:
                for n, line in enumerate(fh, 1):
                    if rx.search(line):
                        hits.append((path, n, line.strip()))
        result[name] = (len(scope), hits)
    return result


def parse_floors(text, where):
    data = json.loads(text)
    floors = data.get("floors") if isinstance(data, dict) else None
    if not isinstance(floors, dict) or not all(
            isinstance(v, int) and not isinstance(v, bool) and v >= 0 for v in floors.values()):
        raise ValueError(f"{where}: 'floors' must map each counter to a whole number >= 0")
    return floors


def load_floors(repo):
    with open(os.path.join(repo, FLOORS), encoding="utf-8") as fh:
        return parse_floors(fh.read(), FLOORS)


def git(repo, *args):
    return subprocess.run(["git", "-C", repo, *args], capture_output=True, text=True)


def base_floors(repo, base):
    """(the commit where HEAD left `base`, its floors or None when it has no
    floors file). Raises LookupError when there is no such commit, ValueError
    when its floors file does not parse."""
    r = git(repo, "merge-base", "HEAD", base)
    sha = r.stdout.strip()
    if r.returncode != 0 or not sha:
        raise LookupError(f"cannot find the base {base}: "
                          f"{r.stderr.strip() or 'no common ancestor with HEAD'}")
    listed = git(repo, "ls-tree", "--name-only", sha, "--", FLOORS)
    if listed.returncode != 0:
        raise LookupError(f"cannot list the base {sha}: {listed.stderr.strip()}")
    if listed.stdout.strip() != FLOORS:
        return sha, None
    shown = git(repo, "show", f"{sha}:{FLOORS}")
    if shown.returncode != 0:
        raise LookupError(f"cannot read {FLOORS} at the base {sha}: {shown.stderr.strip()}")
    return sha, parse_floors(shown.stdout, f"{FLOORS} at {sha}")


def check(repo, base=None, out=sys.stdout, err=sys.stderr):
    try:
        floors = load_floors(repo)
    except (OSError, ValueError) as e:
        print(f"debt-ratchet: cannot read the floors: {e}", file=err)
        return 1
    problems = []
    if base is not None:
        # A floor only falls: held to the floors of the commit this change
        # started from, so a raise cannot ride in with the debt it admits.
        try:
            sha, old = base_floors(repo, base)
        except LookupError as e:
            print(f"debt-ratchet: {e}", file=err)
            return 1
        except ValueError as e:
            print(f"debt-ratchet: cannot read the base's floors: {e}", file=err)
            return 1
        if old is None:
            print(f"debt-ratchet: no floors at the base {sha[:12]} ({base}): "
                  f"these are the first", file=out)
        else:
            for name in sorted(set(floors) & set(old)):
                if floors[name] > old[name]:
                    problems.append(
                        f"{name}: floor {floors[name]} is above the base's floor {old[name]} "
                        f"at {sha[:12]} ({base}): a floor only falls; new debt is the "
                        f"owner's decision, not a raised floor")
    unknown = sorted(set(floors) - set(COUNTERS))
    missing = sorted(set(COUNTERS) - set(floors))
    if unknown:
        problems.append(f"{FLOORS} names counters this script does not know: {', '.join(unknown)}")
    if missing:
        problems.append(f"{FLOORS} has no floor for: {', '.join(missing)}")
    results = scan(repo, tracked(repo))
    for name, (nfiles, hits) in results.items():
        count = len(hits)
        if nfiles == 0:
            problems.append(f"{name}: no tracked file in its scope; a scan that guards nothing fails")
            continue
        if name not in floors:
            continue
        floor = floors[name]
        print(f"debt-ratchet: {name}: {count} (floor {floor}) in {nfiles} files", file=out)
        if count > floor:
            lines = "".join(f"\n    {p}:{n}: {t}" for p, n, t in hits)
            problems.append(f"{name}: {count} is above its floor {floor}: new debt "
                            f"({COUNTERS[name][0]}). Every hit:{lines}")
        elif count < floor:
            problems.append(f"{name}: {count} is below its floor {floor}: lower the floor "
                            f"to {count} in {FLOORS}, so it cannot come back")
    for p in problems:
        print(f"debt-ratchet: FAIL {p}", file=err)
    if problems:
        return 1
    print(f"debt-ratchet: ok, {len(COUNTERS)} counters at their floors", file=out)
    return 0


def main(argv):
    args = list(argv)
    base = None
    if "--base" in args:
        i = args.index("--base")
        if i + 1 >= len(args):
            print("debt-ratchet: --base needs a revision", file=sys.stderr)
            return 1
        base = args[i + 1]
        del args[i:i + 2]
    counts = "--counts" in args
    args = [a for a in args if a != "--counts"]
    repo = os.path.abspath(args[0] if args else ".")
    if counts:
        for name, (nfiles, hits) in scan(repo, tracked(repo)).items():
            print(f"{name}: {len(hits)} in {nfiles} files")
        return 0
    return check(repo, base=base, out=sys.stdout, err=sys.stderr)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
