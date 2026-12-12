"""No shipped text sends the owner to another console (owner directive 11,
2026-12-11): the setup screen is tty1, what the node's monitor shows by itself,
so "Ctrl+Alt+F2" (or any Ctrl+Alt+Fn) in a page, a message, the image or a
runbook would send a novice to an empty console. Build Records keep history
and are not read. Record: docs/build-records/2026-12-12-setup-screen-tty1.md
"""

import os
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
# What a user sees or follows: the pages, the daemon, the image, the installer, the runbooks.
SHIPPED = ("README.md", "ui/src", "control-plane/apps", "control-plane/crates", "image/rootfs",
           "image/installer", "docs/runbooks", "docs/help")
HINT = "Ctrl+Alt+F"


def tracked():
    out = subprocess.run(["git", "-C", REPO, "ls-files", "-z", "--", *SHIPPED],
                         capture_output=True, check=True).stdout
    return [p for p in out.decode("utf-8").split("\0") if p]


class NoConsoleSwitchHint(unittest.TestCase):
    def test_the_tracked_list_is_read(self):
        files = tracked()
        self.assertIn("control-plane/crates/rikuri-control/src/console.rs", files)
        self.assertIn("ui/src/i18n/en.json", files)
        self.assertIn("docs/runbooks/install-node.md", files)

    def test_no_shipped_text_names_a_console_switch(self):
        found = []
        for rel in tracked():
            with open(os.path.join(REPO, rel), "rb") as f:
                data = f.read()
            if b"\0" in data:   # a binary file (an image, a font)
                continue
            for n, line in enumerate(data.decode("utf-8", "replace").splitlines(), 1):
                if HINT in line:
                    found.append("%s:%d: %s" % (rel, n, line.strip()[:120]))
        self.assertEqual(found, [], "\n".join(found))


if __name__ == "__main__":
    unittest.main()
