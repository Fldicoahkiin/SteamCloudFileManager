import asyncio
import os
import stat
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
import scfm


class Scfm(unittest.TestCase):
    def run_script(self, body: str):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "scfm")
            with open(path, "w", encoding="utf-8") as file:
                file.write(f"#!/bin/sh\n{body}\n")
            os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)
            return asyncio.run(scfm.run(path, folder, "status", "480"))

    def test_the_answer_is_read_as_json(self):
        self.assertEqual(self.run_script('echo "{\\"arguments\\": \\"$*\\"}"'), {"arguments": "--json status 480"})

    def test_an_error_names_the_reason(self):
        with self.assertRaisesRegex(scfm.ScfmError, "no Steam"):
            self.run_script("echo '{\"error\": \"no Steam\"}'; exit 1")

    def test_a_crash_shows_what_it_printed(self):
        with self.assertRaisesRegex(scfm.ScfmError, "missing library"):
            self.run_script("echo missing library >&2; exit 127")

    def test_a_partial_operation_has_a_problem(self):
        steps = [{"error": None}, {"error": "offline"}]
        self.assertEqual(scfm.problem({"state": "partial", "steps": steps}), "offline")
        self.assertIsNone(scfm.problem({"state": "done", "steps": steps}))


if __name__ == "__main__":
    unittest.main()
