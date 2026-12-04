#!/usr/bin/env python3
"""Tests for scripts/install-systemd.sh (run: python3 scripts/lib/test_systemd.py).

systemctl and loginctl are replaced by fakes that record their calls, and the
unit is written to a temporary XDG_CONFIG_HOME – the real user systemd is not
touched.
"""

import os
import subprocess
import tempfile
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SCRIPT = os.path.join(ROOT, "scripts", "install-systemd.sh")

# fake systemctl: logs the call; `is-active` answers from $FAKE_ACTIVE (0 = running)
FAKE_SYSTEMCTL = """#!/bin/sh
echo "systemctl $*" >> "$CALL_LOG"
case "$*" in *is-active*) exit "${FAKE_ACTIVE:-0}" ;; esac
exit 0
"""
# fake loginctl: lingering from $FAKE_LINGER
FAKE_LOGINCTL = """#!/bin/sh
echo "loginctl $*" >> "$CALL_LOG"
case "$1" in show-user) echo "${FAKE_LINGER:-no}" ;; esac
exit 0
"""


class InstallSystemdTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        bindir = os.path.join(self.tmp.name, "bin")
        os.makedirs(bindir)
        for name, body in (("systemctl", FAKE_SYSTEMCTL), ("loginctl", FAKE_LOGINCTL)):
            path = os.path.join(bindir, name)
            with open(path, "w") as f:
                f.write(body)
            os.chmod(path, 0o755)
        self.config = os.path.join(self.tmp.name, "config")
        self.log = os.path.join(self.tmp.name, "calls.log")
        self.unit = os.path.join(self.config, "systemd", "user", "symoi.service")
        self.env = dict(os.environ, PATH=bindir + os.pathsep + os.environ["PATH"], XDG_CONFIG_HOME=self.config,
                        CALL_LOG=self.log, FAKE_ACTIVE="0", FAKE_LINGER="no", USER="tester")

    def tearDown(self):
        self.tmp.cleanup()

    def run_script(self, *args, **env):
        return subprocess.run([SCRIPT, *args], env=dict(self.env, **env), capture_output=True, text=True, timeout=60)

    def calls(self):
        if not os.path.exists(self.log):
            return []
        with open(self.log) as f:
            return f.read().splitlines()

    def read_unit(self):
        with open(self.unit) as f:
            return f.read()

    def test_install_writes_enables_and_starts(self):
        r = self.run_script("install")
        self.assertEqual(r.returncode, 0, r.stderr)
        unit = self.read_unit()
        self.assertIn(f"WorkingDirectory={ROOT}\n", unit)
        self.assertIn(f"ExecStart=/bin/bash {ROOT}/scripts/run.sh start\n", unit, "no trailing space without options")
        self.assertIn("Description=Symoi server monitoring (scripts/run.sh start)\n", unit)
        self.assertIn("WantedBy=default.target", unit)
        self.assertIn("SuccessExitStatus=130 143", unit, "a stop by signal is not a failure")
        self.assertNotIn("@ROOT@", unit)
        self.assertNotIn("@ARGS@", unit)
        calls = self.calls()
        for c in ("systemctl --user daemon-reload", "systemctl --user enable symoi.service",
                  "systemctl --user restart symoi.service", "loginctl enable-linger tester"):
            self.assertIn(c, calls)
        self.assertLess(calls.index("systemctl --user daemon-reload"), calls.index("systemctl --user restart symoi.service"))

    def test_run_options_are_passed_on(self):
        r = self.run_script("install", "--release")
        self.assertEqual(r.returncode, 0, r.stderr)
        unit = self.read_unit()
        self.assertIn(f"ExecStart=/bin/bash {ROOT}/scripts/run.sh start --release\n", unit)
        self.assertIn("(scripts/run.sh start --release)", unit)

    def test_install_is_the_default_command(self):
        self.assertEqual(self.run_script().returncode, 0)
        self.assertTrue(os.path.exists(self.unit))

    def test_detach_is_rejected_and_nothing_written(self):
        for opt in ("-d", "--detach"):
            r = self.run_script("install", opt)
            self.assertNotEqual(r.returncode, 0)
            self.assertIn("--detach", r.stderr)
            self.assertFalse(os.path.exists(self.unit))
        self.assertEqual(self.calls(), [])

    def test_linger_already_enabled(self):
        r = self.run_script("install", FAKE_LINGER="yes")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertNotIn("loginctl enable-linger tester", self.calls())

    def test_uninstall_stops_disables_and_removes(self):
        self.assertEqual(self.run_script("install").returncode, 0)
        r = self.run_script("uninstall")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertFalse(os.path.exists(self.unit))
        self.assertIn("systemctl --user disable --now symoi.service", self.calls())
        self.assertNotIn("loginctl disable-linger tester", self.calls(), "lingering is left as it is")

    def test_help(self):
        r = self.run_script("--help")
        self.assertEqual(r.returncode, 0)
        self.assertIn("uninstall", r.stdout)
        self.assertEqual(self.calls(), [])


if __name__ == "__main__":
    unittest.main()
