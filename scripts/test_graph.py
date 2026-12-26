"""Synthetic fixtures only. Graphify itself is optional, including on CI."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import bis_graph as graph


class Navigation(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name).resolve()
        cache = self.root / "mirror"
        self.index = cache / "graphify-out/graph.json"
        changes = patch.multiple(graph, ROOT=self.root, CACHE=cache, INDEX=self.index, STAMP=cache / "snapshot.sha256")
        changes.start()
        self.addCleanup(changes.stop)
        self.files = {"src/test.rs": b"fn dispatch() {}"}

    def test_only_selected_tracked_files(self):
        (self.root / "src").mkdir()
        (self.root / "src/test.rs").write_bytes(self.files["src/test.rs"])
        listing = b"src/test.rs\0src/confidential.yaml\0local/test.py\0README.md\0"
        with patch.object(graph.subprocess, "check_output", return_value=listing):
            self.assertEqual(graph.sources(self.root), self.files)

    def test_missing_tool_and_explicit_read_only_fallback(self):
        with patch.object(graph, "sources", return_value=self.files), patch.object(graph, "invoke") as invoke:
            for tool in (None, "graphify"):
                with patch.object(graph, "executable", return_value=tool):
                    self.assertIn("src/test.rs:1", graph.run("query", "dispatch", 80, True))
            invoke.assert_not_called()
        self.assertFalse(self.index.exists())

    def test_refresh_reuse_changes_and_corruption(self):
        def extract(*args):
            index = args[-1] / "graphify-out/graph.json"
            index.parent.mkdir(parents=True, exist_ok=True)
            index.write_text(json.dumps({"nodes": [{"id": "test"}]}), encoding="utf-8")

        with patch.object(graph, "sources", return_value=self.files), patch.object(graph, "invoke", side_effect=extract) as invoke:
            self.assertEqual(graph.status(self.files), "missing")
            graph.refresh("test", self.files)
            graph.refresh("test", self.files)
            self.assertEqual(invoke.call_count, 1)
            self.files["src/test.rs"] += b"\n"
            self.assertEqual(graph.status(self.files), "stale")
            graph.refresh("test", self.files)
            self.assertEqual(invoke.call_count, 2)
            self.index.write_bytes(b"bad")
            self.assertEqual(graph.status(self.files), "stale")

    def test_exact_caller_paths_survive_truncated_graph_output(self):
        files = {"src/main.rs": b"policy.register_script(input)", "src/project.rs": b"\npolicy.register_script(file)",
                 "src/other.rs": b"unregister_script()"}
        with patch.object(graph, "sources", return_value=files), patch.object(graph, "status", return_value="ready"), \
                patch.object(graph, "executable", return_value="graphify"), \
                patch.object(graph, "invoke", return_value="NODE " + "x" * 800):
            text = graph.run("query", "register_script", 64, True)[:256]
            self.assertIn("src/main.rs:1", text)
            self.assertIn("src/project.rs:2", text)
            self.assertNotIn("other.rs", text)

    def test_related_finds_both_callers_and_callees(self):
        data = {"nodes": [{"id": x, "source_file": f"src/{x}.rs"} for x in "abc"],
                "links": [{"source": "a", "target": "b"}, {"source": "b", "target": "c"}]}
        self.assertEqual(graph.related(data, {"src/b.rs"}), "src/a.rs, src/c.rs")


if __name__ == "__main__":
    unittest.main()
