"""Offline regression checks for the ENG-01.1 documentation verifier."""
import tempfile
import unittest
from pathlib import Path

from check_docs import cli_errors, link_errors, version_errors


class Documentation(unittest.TestCase):
    def test_links_and_anchors(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            (root / "guide.md").write_text("# Transfer a report\n", encoding="utf-8")
            (root / "README.md").write_text(
                "[ok](guide.md#transfer-a-report) [external](https://example.invalid)\n"
                "[bad](guide.md#missing) [missing](other.md) [outside](../)\n", encoding="utf-8")
            errors = list(link_errors(root, ["README.md"]))
            self.assertEqual(len(errors), 3)
            self.assertIn("missing anchor", errors[0])
            self.assertTrue(all("README.md:2" in e for e in errors))

    def test_missing_release_and_stale_image(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            (root / "README.md").write_text("docker run bis:1.0.0", encoding="utf-8")
            errors = list(version_errors(root, "1.5.0"))
            self.assertIn("docs/releases/v1.5.0.md missing", errors)
            self.assertIn("README.md uses stale image 1.0.0", errors)

    def test_single_file_flags(self):
        commands = "./bis --config report.yaml --obsolete\n" + r".\bis.exe --new" + "\n./bis run demo --port 0"
        self.assertEqual(list(cli_errors(commands, "--config --new")), ["README.md unknown BIS flag --obsolete"])


if __name__ == "__main__":
    unittest.main()
