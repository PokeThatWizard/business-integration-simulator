"""Offline release rehearsals. No credentials, uploads or container service required."""
from hashlib import sha256
from io import BytesIO
import unittest
import zipfile
import release


class Publication(unittest.TestCase):
    def setUp(self):
        self.sha = "a" * 40
        self.run = dict(head_sha=self.sha, head_branch="main", event="push",
                        path=".github/workflows/ci.yml", status="completed", conclusion="success")
        self.request = dict(version="1.0.0", tag="v1.0.0", reviewed=self.sha,
                            approval="publish-v1.0.0", head=self.sha, main=self.sha,
                            remote_tag=self.sha, run=self.run)

    def test_allowed(self):
        release.gate(**self.request)

    def test_missing_approval(self):
        self.request["approval"] = ""
        with self.assertRaisesRegex(ValueError, "approval"):
            release.gate(**self.request)

    def test_changed_revision(self):
        for key in ("head", "reviewed", "main", "remote_tag"):
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "revision"):
                release.gate(**{**self.request, key: "b" * 40})

    def test_failed_checks(self):
        for key, value in (("conclusion", "failure"), ("event", "pull_request"),
                           ("path", ".github/workflows/image.yml"), ("status", "queued")):
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "checks"):
                release.gate(**{**self.request, "run": {**self.run, key: value}})

    def test_repackaging_is_rejected(self):
        inner, outer = BytesIO(), BytesIO()
        with zipfile.ZipFile(inner, "w") as archive:
            archive.writestr("bis-1.0.0-windows-x86_64/REVISION", self.sha)
        with zipfile.ZipFile(outer, "w") as archive:
            archive.writestr("bis-1.0.0-windows-x86_64.zip", inner.getvalue())
        data = outer.getvalue()
        digest = "sha256:" + sha256(data).hexdigest()
        self.assertEqual(release.unwrap(data, digest, "1.0.0", "windows", self.sha)[1], inner.getvalue())
        with self.assertRaisesRegex(ValueError, "digest"):
            release.unwrap(data + b"x", digest, "1.0.0", "windows", self.sha)
        with self.assertRaisesRegex(ValueError, "revision"):
            release.unwrap(data, digest, "1.0.0", "windows", "b" * 40)


if __name__ == "__main__":
    unittest.main()
