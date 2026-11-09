#!/usr/bin/env python3
"""Tests for scripts/lib/config.py (run: python3 scripts/lib/test_config.py)."""

import os
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import config  # noqa: E402

ROOT = config.ROOT
EXAMPLE = os.path.join(ROOT, "config.example.yaml")


def write(text: str) -> str:
    f = tempfile.NamedTemporaryFile("w", suffix=".yaml", delete=False)
    f.write(text)
    f.close()
    return f.name


class ParserTests(unittest.TestCase):
    def test_minimal_parser_matches_pyyaml_on_example(self):
        try:
            import yaml  # type: ignore
        except ImportError:
            self.skipTest("PyYAML not installed")
        with open(EXAMPLE, encoding="utf-8") as f:
            text = f.read()
        self.assertEqual(config.parse_minimal(text), yaml.safe_load(text))

    def test_minimal_parser_scalars_and_comments(self):
        d = config.parse_minimal(
            'a:\n  s: "x # not a comment"  # comment\n  n: 42\n  b: true\n  e: ""\n  q: \'it\'\'s\'\nz: plain text\n'
        )
        self.assertEqual(d, {"a": {"s": "x # not a comment", "n": 42, "b": True, "e": "", "q": "it's"}, "z": "plain text"})

    def test_minimal_parser_rejects_garbage(self):
        with self.assertRaises(ValueError):
            config.parse_minimal("just text\n")


class ResolveTests(unittest.TestCase):
    def test_example_resolves_to_defaults_without_problems(self):
        values, problems = config.resolve(EXAMPLE)
        self.assertEqual(problems, [])
        self.assertEqual(values, {k: d for k, (d, _) in config.SCHEMA.items()})

    def test_missing_file_gives_defaults(self):
        values, _ = config.resolve("/nonexistent/config.yaml")
        self.assertEqual(values["database.port"], 55433)

    def test_validation(self):
        p = write("database:\n  port: 99999\n  user: alice\nbackend:\n  port: abc\n  bogus: 1\n")
        values, problems = config.resolve(p)
        self.assertEqual(values["database.user"], "alice")
        self.assertEqual(values["backend.port"], 8080, "invalid value falls back to the default")
        text = "\n".join(problems)
        self.assertIn("backend.port: expected a number", text)
        self.assertIn("database.port: port must be between 1 and 65535", text)
        self.assertIn("unknown setting 'backend.bogus'", text)

    def test_env_vars_and_url_encoding(self):
        p = write("database:\n  user: app\n  password: 'p@ss w/rd:1'\n  name: mon\n  port: 6000\npaths:\n  run_dir: state\n")
        values, _ = config.resolve(p)
        env = config.env_vars(values)
        self.assertEqual(env["DATABASE_URL"], "postgres://app:p%40ss%20w%2Frd%3A1@127.0.0.1:6000/mon")
        self.assertEqual(env["SYMO_DB_URL_CONTAINER"], "postgres://app:p%40ss%20w%2Frd%3A1@db:5432/mon")
        self.assertEqual(env["SYMO_DB_PASSWORD"], "p@ss w/rd:1")
        self.assertEqual(env["SYMO_DB_EXTERNAL"], "0")
        self.assertEqual(env["SYMO_RUN_DIR"], os.path.join(ROOT, "state"), "relative to the repository")

    def test_external_database_url(self):
        p = write("database:\n  url: postgres://u:p@db.example.com:5432/x\n")
        env = config.env_vars(config.resolve(p)[0])
        self.assertEqual(env["DATABASE_URL"], "postgres://u:p@db.example.com:5432/x")
        self.assertEqual(env["SYMO_DB_EXTERNAL"], "1")

    def test_environment_overrides_and_derived_values(self):
        values, _ = config.resolve(EXAMPLE)
        problems = config.apply_env(values, {"SYMO_DB_PORT": "55533", "SYMO_BACKEND_PORT": "x", "SYMO_HOST_KEY_CHECKING": "1"})
        env = config.env_vars(values)
        self.assertEqual(env["SYMO_DB_PORT"], "55533")
        self.assertIn(":55533/", env["DATABASE_URL"], "derived URL follows the override")
        self.assertEqual(env["SYMO_BACKEND_PORT"], "8080")
        self.assertEqual(env["SYMO_HOST_KEY_CHECKING"], "true")
        self.assertTrue(any("SYMO_BACKEND_PORT" in p for p in problems))

    def test_shell_output_is_quoted(self):
        p = write("database:\n  password: \"it's $(rm -rf /)\"\n")
        with mock.patch.dict(os.environ, {}, clear=False):
            for k in config.ENV_OVERRIDES:
                os.environ.pop(k, None)
            from io import StringIO
            with mock.patch("sys.stdout", new=StringIO()) as out:
                self.assertEqual(config.main(["shell", p]), 0)
        line = [l for l in out.getvalue().splitlines() if l.startswith("export SYMO_DB_PASSWORD=")][0]
        self.assertEqual(line, "export SYMO_DB_PASSWORD='it'\"'\"'s $(rm -rf /)'")


if __name__ == "__main__":
    unittest.main(verbosity=1)
