"""Local graph over an isolated copy of tracked development source only."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
CACHE = ROOT / "target/engineering/graph"
INDEX = CACHE / "graphify-out/graph.json"
STAMP = CACHE / "snapshot.sha256"
FOLDERS = ("src/", "tests/", "xtask/src/", "scripts/", "examples/", "experiments/amqp/")
EXTENSIONS = {".rs", ".js", ".cjs", ".cs", ".py"}


def executable():
    local = ROOT / ("local/graphify-venv/Scripts/graphify.exe" if sys.platform == "win32"
                    else "local/graphify-venv/bin/graphify")
    return str(local) if local.is_file() else shutil.which("graphify")


def sources(root):
    listing = subprocess.check_output(["git", "ls-files", "-z", "--", *FOLDERS], cwd=root)
    result = {}
    for name in sorted(set(listing.decode().split("\0"))):
        path = root / name
        if not name.startswith(FOLDERS) or path.suffix not in EXTENSIONS:
            continue
        if path.is_symlink() or path.resolve() != path.absolute() or not path.is_file():
            raise ValueError(f"unavailable or linked input {name}")
        result[name] = path.read_bytes()
    if not result:
        raise ValueError("no tracked code")
    return result


def digest(files):
    state = hashlib.sha256()
    for name, data in sorted(files.items()):
        state.update(name.encode() + b"\0" + hashlib.sha256(data).digest())
    return state.hexdigest()


def index_digest():
    return hashlib.sha256(INDEX.read_bytes()).hexdigest()


def status(files):
    if not STAMP.is_file() or not INDEX.is_file():
        return "missing"
    if STAMP.read_bytes().strip() != (digest(files) + " " + index_digest()).encode("ascii"):
        return "stale"
    return "ready"


def invoke(tool, args, timeout, directory=None):
    with tempfile.TemporaryFile() as log:
        proc = subprocess.run([tool, *args], cwd=directory or CACHE, stdin=subprocess.DEVNULL,
                              stdout=log, stderr=subprocess.STDOUT, timeout=timeout)
        log.seek(0)
        if proc.returncode:
            raise ValueError(f"Graphify {args[0]} failed with exit {proc.returncode}")
        return log.read(65536).decode("utf-8", errors="replace")


def refresh(tool, files):
    if status(files) == "ready":
        return "ready (unchanged)"
    if CACHE.resolve() != CACHE.absolute():
        raise ValueError("unsafe graph cache")
    CACHE.mkdir(parents=True, exist_ok=True)
    STAMP.unlink(missing_ok=True)
    # Retain only the extractor cache between runs. Give each scan a fresh input tree.
    with tempfile.TemporaryDirectory(dir=CACHE) as folder:
        mirror = Path(folder)
        for name, data in files.items():
            dest = mirror / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(data)
        cache = CACHE / "graphify-out"
        if cache.is_dir():
            shutil.copytree(cache, mirror / "graphify-out")
        invoke(tool, ["extract", ".", "--code-only", "--no-label", "--no-viz"], 180, mirror)
        output = mirror / "graphify-out"
        if not (output / "graph.json").is_file():
            raise ValueError("no graph produced")
        shutil.copytree(output, cache, dirs_exist_ok=True)
    if not json.loads(INDEX.read_bytes()).get("nodes") or digest(sources(ROOT)) != digest(files):
        raise ValueError("empty index or sources changed during refresh")
    STAMP.write_text(digest(files) + " " + index_digest(), encoding="ascii")
    return f"ready ({len(files)} tracked files)"


def fallback(files, query):
    words = {w.lower() for w in re.findall(r"\w+", query)}
    matches = []
    for name, data in files.items():
        for number, line in enumerate(data.decode("utf-8", errors="replace").splitlines(), 1):
            if words.intersection(re.findall(r"\w+", line.lower())):
                matches.append(f"{name}:{number} {line.strip()[:140]}")
                if len(matches) >= 80:
                    return "\n".join(matches)
    return "\n".join(matches) or "No literal matches. Check the registry and sources."


def locations(files, query):
    """Put exact symbol locations ahead of potentially truncated traversal output."""
    if not re.fullmatch(r"[A-Za-z_]\w*", query):
        return ""
    pattern = re.compile(rb"\b" + re.escape(query.encode()) + rb"\b")
    hits = []
    for path in sorted(files, key=lambda p: (not p.startswith("src/"), p)):
        lines = [str(n) for n, line in enumerate(files[path].splitlines(), 1) if pattern.search(line)]
        if lines:
            hits.append(f"{path}:{','.join(lines[:4])}" + ("..." if len(lines) > 4 else ""))
    return "Exact matches | " + " ".join(hits[:12]) + (" ..." if len(hits) > 12 else "") + "\n" if hits else ""


def related(index, inputs):
    paths = {node["id"]: node.get("source_file", "") for node in index["nodes"]}
    neighbors = set()
    for edge in index["links"]:
        a, b = paths.get(edge["source"]), paths.get(edge["target"])
        if b in inputs:
            a, b = b, a
        if a in inputs and b and b not in inputs and b.startswith(FOLDERS):
            neighbors.add(b)
    return ", ".join(sorted(neighbors)[:10]) or "no direct file links"


def run(mode, query, budget, no_refresh):
    tool = executable()
    if not tool and mode == "status":
        return "unavailable (registry remains usable)"
    files = sources(ROOT)
    if mode == "related":
        if not tool or status(files) != "ready":
            return "unavailable or stale, using registry"
        return related(json.loads(INDEX.read_bytes()), set(query.split(",")))
    if mode == "status":
        return f"{status(files)} | {len(files)} tracked files"
    if mode == "refresh":
        if not tool:
            raise ValueError("Graphify unavailable. Use graph query for source search.")
        return refresh(tool, files)
    if not query.strip() or query.startswith("-") or len(query) > 256:
        raise ValueError("expected a short symbol or search phrase")
    if tool:
        try:
            if not no_refresh and status(files) != "ready":
                refresh(tool, files)
            if status(files) == "ready":
                answer = invoke(tool, ["query", query, "--budget", str(budget)], 30)
                if "NODE " in answer:
                    return locations(files, query) + answer
        except (OSError, ValueError, subprocess.SubprocessError):
            pass
    return locations(files, query) + "Source fallback (no usable graph result)\n" + fallback(files, query)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("mode", choices=["status", "refresh", "query", "related"])
    parser.add_argument("query", nargs="?", default="")
    parser.add_argument("--budget", type=int, required=True)
    parser.add_argument("--no-refresh", action="store_true")
    args = parser.parse_args()
    try:
        result = run(args.mode, args.query, args.budget, args.no_refresh)
        sys.stdout.buffer.write(result.encode("utf-8") + b"\n")
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        raise SystemExit(str(error))
