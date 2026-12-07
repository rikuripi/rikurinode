"""Tests for scripts/quality/debt_ratchet.py, the gate's debt ratchet (TEST-04).

Each test builds a throwaway git repository: debt above a floor fails and
names every hit by file and line; debt below a floor fails until the floor
falls; a counter with no tracked file fails; an unknown or missing counter in
the floors file fails; untracked files, docs/ and the ratchet's own files are
not counted; and the repository's own floors hold at HEAD.
Record: docs/build-records/2026-12-07-b0-3-debt-ratchet.md
Run: python3 -m unittest discover -s scripts/quality/tests -p 'test_*.py'
"""
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import debt_ratchet as dr  # noqa: E402

REPO = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))

# One file in every counter's scope, none of them holding debt.
CLEAN = {
    "a.rs": "fn main() {}\n",
    "a.py": "print('hi')\n",
    "ui/src/a.ts": "export const x: number = 1;\n",
    "ui/src/b.svelte": "<script lang=\"ts\">let y = 2;</script>\n",
    "s.sh": "#!/bin/sh\necho hi\n",
}
# One line of debt per counter (written here so the scan of the real
# repository, which skips this file, never sees them).
DEBT = {
    "rust_lint_allows": ("a.rs", "#[allow(dead_code)]"),
    "rust_ignored_tests": ("a.rs", "#[ignore]"),
    "python_test_skips": ("a.py", "@unittest.skip('later')"),
    "python_noqa": ("a.py", "import os  # noqa: F401"),
    "python_shell_calls": ("a.py", "subprocess.run(c, shell=True)"),
    "ts_suppressions": ("ui/src/a.ts", "// @ts-ignore"),
    "ts_any": ("ui/src/a.ts", "let z: any = 1;"),
    "ui_test_skips": ("ui/src/a.ts", "test.only('x', () => {});"),
    "shellcheck_disables": ("s.sh", "# shellcheck disable=SC2086"),
    "todo_markers": ("s.sh", "# TODO later"),
}


def zero_floors():
    return {name: 0 for name in dr.COUNTERS}


class Ratchet(unittest.TestCase):
    def make(self, files=None, floors=None, raw_floors=None, track=True):
        root = tempfile.mkdtemp()
        self.addCleanup(subprocess.run, ["rm", "-rf", root], check=True)
        content = dict(CLEAN if files is None else files)
        if raw_floors is None:
            raw_floors = json.dumps({"floors": zero_floors() if floors is None else floors})
        content[dr.FLOORS] = raw_floors
        for path, text in content.items():
            full = os.path.join(root, path)
            os.makedirs(os.path.dirname(full), exist_ok=True)
            with open(full, "w", encoding="utf-8") as fh:
                fh.write(text)
        subprocess.run(["git", "init", "-q", root], check=True)
        if track:
            subprocess.run(["git", "-C", root, "add", "-A"], check=True)
        return root

    def run_check(self, root):
        out, err = io.StringIO(), io.StringIO()
        rc = dr.check(root, out=out, err=err)
        return rc, out.getvalue(), err.getvalue()

    def test_clean_tree_at_zero_floors_passes(self):
        rc, out, err = self.run_check(self.make())
        self.assertEqual(rc, 0, err)
        self.assertIn(f"ok, {len(dr.COUNTERS)} counters at their floors", out)

    def test_every_counter_catches_its_form_and_names_the_line(self):
        self.assertEqual(set(DEBT), set(dr.COUNTERS))
        for name, (path, line) in DEBT.items():
            with self.subTest(counter=name):
                files = dict(CLEAN)
                files[path] = files[path] + line + "\n"
                rc, _, err = self.run_check(self.make(files))
                self.assertEqual(rc, 1)
                self.assertIn(f"{name}: 1 is above its floor 0", err)
                self.assertIn(f"{path}:{files[path].count(chr(10))}: {line}", err)
                # Only this counter fails: the patterns do not overlap.
                self.assertEqual(err.count("is above its floor"), 1, err)

    def test_debt_at_its_floor_passes(self):
        files = dict(CLEAN)
        files["a.rs"] += "#[allow(dead_code)]\n#[allow(unused)]\n"
        floors = zero_floors()
        floors["rust_lint_allows"] = 2
        rc, out, err = self.run_check(self.make(files, floors))
        self.assertEqual(rc, 0, err)
        self.assertIn("rust_lint_allows: 2 (floor 2)", out)

    def test_debt_one_above_its_floor_fails(self):
        files = dict(CLEAN)
        files["a.rs"] += "#[allow(dead_code)]\n#[allow(unused)]\n"
        floors = zero_floors()
        floors["rust_lint_allows"] = 1
        rc, _, err = self.run_check(self.make(files, floors))
        self.assertEqual(rc, 1)
        self.assertIn("rust_lint_allows: 2 is above its floor 1", err)
        self.assertIn("a.rs:2:", err)
        self.assertIn("a.rs:3:", err)

    def test_debt_below_its_floor_fails_until_the_floor_falls(self):
        floors = zero_floors()
        floors["python_noqa"] = 1
        rc, _, err = self.run_check(self.make(floors=floors))
        self.assertEqual(rc, 1)
        self.assertIn("python_noqa: 0 is below its floor 1: lower the floor to 0", err)

    def test_a_counter_with_no_file_in_scope_fails(self):
        files = dict(CLEAN)
        del files["s.sh"]
        rc, _, err = self.run_check(self.make(files))
        self.assertEqual(rc, 1)
        self.assertIn("shellcheck_disables: no tracked file in its scope", err)
        # todo_markers still has .rs, .py and .ts files to scan.
        self.assertNotIn("todo_markers: no tracked file", err)

    def test_untracked_files_count_for_nothing(self):
        rc, _, err = self.run_check(self.make(track=False))
        self.assertEqual(rc, 1)
        self.assertIn("rust_lint_allows: no tracked file in its scope", err)

    def test_unknown_and_missing_counters_fail(self):
        floors = zero_floors()
        del floors["ts_any"]
        floors["made_up"] = 3
        rc, _, err = self.run_check(self.make(floors=floors))
        self.assertEqual(rc, 1)
        self.assertIn("does not know: made_up", err)
        self.assertIn("has no floor for: ts_any", err)

    def test_malformed_floors_fail(self):
        for raw in ("not json", json.dumps({"floors": []}),
                    json.dumps({"floors": {"ts_any": -1}}),
                    json.dumps({"floors": {"ts_any": True}}),
                    json.dumps({"floors": {"ts_any": 1.5}}),
                    json.dumps({})):
            with self.subTest(raw=raw):
                rc, _, err = self.run_check(self.make(raw_floors=raw))
                self.assertEqual(rc, 1)
                self.assertIn("cannot read the floors", err)

    def test_docs_and_the_ratchet_itself_are_not_counted(self):
        files = dict(CLEAN)
        files["docs/evidence/x.py"] = "import os  # noqa\n"
        for path in dr.SELF:
            files[path] = "# TODO noqa shell=True\n"
        rc, _, err = self.run_check(self.make(files))
        self.assertEqual(rc, 0, err)

    def test_globs_reach_nested_paths_and_basenames(self):
        self.assertTrue(dr.in_scope("ui/src/routes/x.svelte", dr.UI))
        self.assertTrue(dr.in_scope("a.rs", dr.RS))
        self.assertTrue(dr.in_scope("control-plane/crates/a/src/b.rs", dr.RS))
        self.assertTrue(dr.in_scope("scripts/quality/hooks/pre-commit", dr.SHELL))
        self.assertFalse(dr.in_scope("image/x.ts", dr.UI))
        self.assertFalse(dr.in_scope("docs/a.rs", dr.RS))

    def test_symlinks_are_not_followed(self):
        root = self.make()
        outside = tempfile.NamedTemporaryFile("w", suffix=".py", delete=False)
        outside.write("import os  # noqa\n")
        outside.close()
        self.addCleanup(os.unlink, outside.name)
        os.symlink(outside.name, os.path.join(root, "link.py"))
        subprocess.run(["git", "-C", root, "add", "link.py"], check=True)
        rc, _, err = self.run_check(root)
        self.assertEqual(rc, 0, err)

    # Verifier PR #200 round 1, I1: a floor raised in the same change as the
    # debt it admits passed. Floors are now also held to the base's floors.
    def commit(self, root, msg="c"):
        subprocess.run(["git", "-C", root, "add", "-A"], check=True)
        subprocess.run(["git", "-C", root, "-c", "user.name=t", "-c", "user.email=t@t",
                        "-c", "core.hooksPath=/dev/null",
                        "commit", "-q", "-m", msg], check=True)
        return subprocess.run(["git", "-C", root, "rev-parse", "HEAD"], check=True,
                              capture_output=True, text=True).stdout.strip()

    def write(self, root, path, text):
        with open(os.path.join(root, path), "w", encoding="utf-8") as fh:
            fh.write(text)

    def floors_text(self, **changes):
        floors = zero_floors()
        floors.update(changes)
        return json.dumps({"floors": floors})

    def run_base(self, root, base):
        out, err = io.StringIO(), io.StringIO()
        rc = dr.check(root, base=base, out=out, err=err)
        return rc, out.getvalue(), err.getvalue()

    def test_a_floor_raised_with_matching_debt_fails_against_the_base(self):
        root = self.make()
        base = self.commit(root)
        self.write(root, "s.sh", CLEAN["s.sh"] + "# TODO later\n")
        self.write(root, dr.FLOORS, self.floors_text(todo_markers=1))
        # Without a base the count matches the raised floor: the hole I1 found.
        self.assertEqual(self.run_check(root)[0], 0)
        rc, _, err = self.run_base(root, base)
        self.assertEqual(rc, 1)
        self.assertIn("todo_markers: floor 1 is above the base's floor 0", err)
        # Committed, the raise is still refused.
        self.commit(root)
        rc, _, err = self.run_base(root, base)
        self.assertEqual(rc, 1)
        self.assertIn("todo_markers: floor 1 is above the base's floor 0", err)

    def test_a_floor_raised_by_one_with_debt_already_there_fails(self):
        files = dict(CLEAN)
        files["a.rs"] += "#[allow(dead_code)]\n"
        root = self.make(files, dict(zero_floors(), rust_lint_allows=1))
        base = self.commit(root)
        self.write(root, "a.rs", files["a.rs"] + "#[allow(unused)]\n")
        self.write(root, dr.FLOORS, self.floors_text(rust_lint_allows=2))
        rc, _, err = self.run_base(root, base)
        self.assertEqual(rc, 1)
        self.assertIn("rust_lint_allows: floor 2 is above the base's floor 1", err)
        self.assertEqual(err.count("above the base's floor"), 1, err)

    def test_a_floor_kept_or_lowered_against_the_base_passes(self):
        files = dict(CLEAN)
        files["a.py"] += "import os  # noqa\n"
        root = self.make(files, dict(zero_floors(), python_noqa=1))
        base = self.commit(root)
        rc, _, err = self.run_base(root, base)
        self.assertEqual(rc, 0, err)
        self.write(root, "a.py", CLEAN["a.py"])
        self.write(root, dr.FLOORS, self.floors_text())
        rc, out, err = self.run_base(root, base)
        self.assertEqual(rc, 0, err)
        self.assertIn(f"ok, {len(dr.COUNTERS)} counters at their floors", out)

    def test_the_base_is_where_this_change_left_the_named_revision(self):
        root = self.make()
        fork = self.commit(root, "fork")
        subprocess.run(["git", "-C", root, "branch", "-q", "trunk"], check=True)
        # The change raises a floor with its debt...
        self.write(root, "s.sh", CLEAN["s.sh"] + "# TODO later\n")
        self.write(root, dr.FLOORS, self.floors_text(todo_markers=1))
        self.commit(root, "raise")
        # ...while trunk reached the same floor in a change of its own.
        subprocess.run(["git", "-C", root, "checkout", "-q", "trunk"], check=True)
        self.write(root, "s.sh", CLEAN["s.sh"] + "# TODO other\n")
        self.write(root, dr.FLOORS, self.floors_text(todo_markers=1))
        self.commit(root, "trunk")
        subprocess.run(["git", "-C", root, "checkout", "-q", "-"], check=True)
        rc, _, err = self.run_base(root, "trunk")
        self.assertEqual(rc, 1, err)
        self.assertIn("todo_markers: floor 1 is above the base's floor 0", err)
        self.assertIn(fork[:12], err)

    def test_a_base_without_floors_is_a_first_baseline(self):
        root = self.make()
        os.unlink(os.path.join(root, dr.FLOORS))
        base = self.commit(root)
        self.write(root, dr.FLOORS, self.floors_text())
        rc, out, err = self.run_base(root, base)
        self.assertEqual(rc, 0, err)
        self.assertIn("no floors at the base", out)

    def test_an_unknown_base_fails(self):
        root = self.make()
        self.commit(root)
        rc, _, err = self.run_base(root, "no-such-revision")
        self.assertEqual(rc, 1)
        self.assertIn("cannot find the base no-such-revision", err)

    def test_malformed_floors_at_the_base_fail(self):
        root = self.make(raw_floors=json.dumps({"floors": {"ts_any": -1}}))
        base = self.commit(root)
        self.write(root, dr.FLOORS, self.floors_text())
        rc, _, err = self.run_base(root, base)
        self.assertEqual(rc, 1)
        self.assertIn("cannot read the base's floors", err)

    def test_the_command_line_takes_the_base(self):
        root = self.make()
        base = self.commit(root)
        self.write(root, "s.sh", CLEAN["s.sh"] + "# TODO later\n")
        self.write(root, dr.FLOORS, self.floors_text(todo_markers=1))
        out, err = io.StringIO(), io.StringIO()
        real = sys.stdout, sys.stderr
        sys.stdout, sys.stderr = out, err
        try:
            rc = dr.main(["--base", base, root])
        finally:
            sys.stdout, sys.stderr = real
        self.assertEqual(rc, 1)
        self.assertIn("is above the base's floor", err.getvalue())

    def test_this_repository_holds_its_floors(self):
        rc, out, err = self.run_check(REPO)
        self.assertEqual(rc, 0, out + err)


if __name__ == "__main__":
    unittest.main()
