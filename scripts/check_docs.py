"""Offline checks for the current BIS documentation and synthetic examples."""
import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parents[1]
FLAGS = re.compile(r"(?<![\w-])--[a-z][a-z0-9-]*")


def version_errors(root, version):
    """Check current references only. Historical notes keep their original versions."""
    notes = f"docs/releases/v{version}.md"
    checks = {
        "README.md": [f"Business Integration Simulator v{version} ", f"releases/tag/v{version})"],
        "PROJECT_SPEC.md": [f"The current release is [v{version}]({notes})"],
        "docs/roadmap.md": [f"Released through [v{version}](releases/v{version}.md)"],
        "CHANGELOG.md": ["## Unreleased", f"## [{version}]({notes})"],
        notes: [f"# Business Integration Simulator v{version}", "## Try it", "## Compatibility", "## Verification"],
        ".github/workflows/ci.yml": [f"docker build --tag bis:{version} "],
        "compose.shared.yaml": [f"business-integration-simulator:{version}" + "}"],
    }
    for name, required in checks.items():
        path = root / name
        if not path.is_file():
            yield f"{name} missing"
            continue
        text = path.read_text(encoding="utf-8")
        for marker in required:
            if marker not in text:
                yield f"{name} missing {marker}"
    for name in ("README.md", "docs/contributing.md", "docs/scripting.md", "docs/transformations.md",
                 "docs/projects.md", notes):
        path = root / name
        if path.is_file():
            for tag in re.findall(r"(?:business-integration-simulator|bis):(\d+\.\d+\.\d+)", path.read_text(encoding="utf-8")):
                if tag != version:
                    yield f"{name} uses stale image {tag}"


def link_errors(root, files):
    anchors = {}
    root = root.resolve()
    for name in files:
        path = root / name
        if not path.is_file():
            yield f"{name} missing"
            continue
        for line, text in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            for link in re.findall(r"\]\(([^)]+)\)", text):
                if re.match(r"[a-zA-Z][\w+.-]*:", link):
                    continue
                ref, _, fragment = unquote(link).partition("#")
                dest = (path.parent / ref if ref else path).resolve()
                if not dest.is_relative_to(root) or not dest.exists():
                    yield f"{name}:{line} broken link {link}"
                elif fragment and dest.suffix == ".md":
                    if dest not in anchors:
                        headings = re.findall(r"^#+ (.+)$", dest.read_text(encoding="utf-8"), re.M)
                        anchors[dest] = {re.sub(r"[^\w -]", "", h.lower()).replace(" ", "-") for h in headings}
                    if fragment not in anchors[dest]:
                        yield f"{name}:{line} missing anchor {link}"


def docs():
    package = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
    version = package["version"]
    if [p["version"] for p in lock["package"] if p["name"] == package["name"]] != [version]:
        yield "Cargo.lock does not match Cargo.toml"
    yield from version_errors(ROOT, version)
    spec = (ROOT / "PROJECT_SPEC.md").read_text(encoding="utf-8")
    roadmap = (ROOT / "docs/roadmap.md").read_text(encoding="utf-8")
    planned = spec.partition("### Planned milestones")[2]
    first = re.search(r"^\| (v\d+\.\d+) \|", planned, re.M)
    if not first or f"next milestone is {first[1]}." not in roadmap:
        yield "roadmap next milestone disagrees with PROJECT_SPEC.md"
    paths = subprocess.check_output(["git", "ls-files", "-z", "--", "*.md"], cwd=ROOT)
    yield from link_errors(ROOT, paths.decode().rstrip("\0").split("\0"))


def cli_errors(text, help_text):
    known = set(FLAGS.findall(help_text))
    for line in text.splitlines():
        # Check literal single-file commands, excluding wrapper programs and project subcommands.
        for command in re.findall(r"(?:\./|\.\\)bis(?:\.exe)? (--[^\x60\n|]+)", line):
            for flag in sorted(set(FLAGS.findall(command)) - known):
                yield f"README.md unknown BIS flag {flag}"


def examples():
    binary = ROOT / "target/release" / ("bis.exe" if sys.platform == "win32" else "bis")
    help_text = subprocess.check_output([binary, "--help"], cwd=ROOT, text=True, encoding="utf-8")
    yield from cli_errors((ROOT / "README.md").read_text(encoding="utf-8"), help_text)
    special = {
        "reporting-fees.yaml": ["--script", "examples/fees-v1.bis"],
        "reporting-references.yaml": ["--allow-transform", "fixed_reference@1"],
    }
    names = subprocess.check_output(["git", "ls-files", "-z", "--", "examples/*.yaml"], cwd=ROOT)
    scenarios = [Path(p) for p in names.decode().split("\0") if p and Path(p).parent == Path("examples")
                 and not p.endswith((".openapi.yaml", "fees-v1.yaml", "fees-v2.yaml"))]
    if not scenarios:
        yield "no bundled scenarios"
    for path in scenarios:
        subprocess.run([binary, "--config", path, "--validate", *special.get(path.name, [])],
                       cwd=ROOT, check=True, timeout=30)
    contract = "examples/reporting.openapi.yaml"
    with tempfile.TemporaryDirectory() as work:
        imported = Path(work) / "imported.json"
        subprocess.run([binary, "--import-openapi", contract, "--output", imported], cwd=ROOT, check=True, timeout=30)
        subprocess.run([binary, "--config", imported, "--strict", "--validate"], cwd=ROOT, check=True, timeout=30)


if __name__ == "__main__":
    if sys.argv[1:] not in ([], ["--examples"]):
        raise SystemExit("use check_docs.py [--examples]")
    issues = list(examples() if sys.argv[1:] else docs())
    if issues:
        raise SystemExit("\n".join(issues))
    print("Bundled examples passed" if sys.argv[1:] else "Documentation checks passed")
