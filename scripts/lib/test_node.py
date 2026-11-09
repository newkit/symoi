#!/usr/bin/env python3
"""Tests for scripts/lib/node.sh (run: python3 scripts/lib/test_node.py).

Regression: after a git pull that added frontend packages (0.0.23: CodeMirror)
an existing node_modules was kept and Vite failed with "Failed to resolve
import". node_modules must be reinstalled whenever package-lock.json changes.
"""

import os
import subprocess
import tempfile
import unittest

NODE_SH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "node.sh")

# fake npm: records the call and creates node_modules like `npm ci` does
FAKE_NPM = """#!/bin/sh
echo "$*" >> "$NPM_LOG"
rm -rf node_modules && mkdir node_modules
"""


class EnsureNodeModulesTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = os.path.join(self.tmp.name, "frontend")
        bindir = os.path.join(self.tmp.name, "bin")
        os.makedirs(self.dir)
        os.makedirs(bindir)
        npm = os.path.join(bindir, "npm")
        with open(npm, "w") as f:
            f.write(FAKE_NPM)
        os.chmod(npm, 0o755)
        self.log = os.path.join(self.tmp.name, "npm.log")
        self.env = dict(os.environ, PATH=bindir + os.pathsep + os.environ["PATH"], NPM_LOG=self.log)
        self.write_lock('{"lockfileVersion": 3, "packages": {}}')

    def tearDown(self):
        self.tmp.cleanup()

    def write_lock(self, text):
        with open(os.path.join(self.dir, "package-lock.json"), "w") as f:
            f.write(text)

    def ensure(self):
        r = subprocess.run(["bash", "-c", 'source "$1" && ensure_node_modules "$2"', "_", NODE_SH, self.dir],
                           env=self.env, capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout

    def installs(self):
        if not os.path.exists(self.log):
            return 0
        with open(self.log) as f:
            return len(f.read().splitlines())

    def test_installs_when_missing_and_only_once(self):
        self.assertIn("Installing", self.ensure())
        self.assertEqual(self.installs(), 1)
        with open(self.log) as f:
            self.assertIn("ci", f.read())
        self.ensure()
        self.assertEqual(self.installs(), 1, "up to date: no second install")

    def test_reinstalls_after_lock_change(self):
        self.ensure()
        self.write_lock('{"lockfileVersion": 3, "packages": {"node_modules/codemirror": {}}}')
        self.assertIn("package-lock.json changed", self.ensure())
        self.assertEqual(self.installs(), 2)
        self.ensure()
        self.assertEqual(self.installs(), 2)

    def test_existing_node_modules_from_before_is_updated(self):
        # the reported case: node_modules installed by an older version (no stamp)
        os.makedirs(os.path.join(self.dir, "node_modules", "react"))
        self.assertIn("Updating", self.ensure())
        self.assertEqual(self.installs(), 1)

    def test_failed_install_is_reported_and_retried(self):
        with open(os.path.join(self.tmp.name, "bin", "npm"), "w") as f:
            f.write('#!/bin/sh\necho "$*" >> "$NPM_LOG"\nexit 1\n')
        r = subprocess.run(["bash", "-c", 'source "$1" && ensure_node_modules "$2"', "_", NODE_SH, self.dir],
                           env=self.env, capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        with open(os.path.join(self.tmp.name, "bin", "npm"), "w") as f:
            f.write(FAKE_NPM)
        self.ensure()
        self.assertEqual(self.installs(), 2, "no stamp after a failed install: tried again")


if __name__ == "__main__":
    unittest.main(verbosity=1)
