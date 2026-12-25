"""Package and exercise a native release build on its target runner."""
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import tomllib

root = Path(__file__).resolve().parents[1]
version = tomllib.loads((root / "Cargo.toml").read_text())["package"]["version"]
system = platform.system().lower()
if system not in ("windows", "linux") or platform.machine().lower() not in ("amd64", "x86_64"):
    raise SystemExit("Distribution requires Windows or Linux x86-64")

binary = "bis.exe" if system == "windows" else "bis"
name = f"bis-{version}-{system}-x86_64"
format_name = "zip" if system == "windows" else "gztar"
output = root / "target" / "dist"
output.mkdir(parents=True, exist_ok=True)
revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip()

with tempfile.TemporaryDirectory() as temp:
    staging = Path(temp) / name
    staging.mkdir()
    shutil.copy2(root / "target" / "release" / binary, staging)
    for file in ("LICENSE", "README.md", "CHANGELOG.md", "PROJECT_SPEC.md",
                 "ENGINEERING_STRATEGY.md", "compose.shared.yaml", "AGENTS.md"):
        shutil.copy2(root / file, staging)
    for file in subprocess.check_output(["git", "ls-files", "examples", "docs"], cwd=root, text=True).splitlines():
        (staging / file).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(root / file, staging / file)
    (staging / "REVISION").write_text(revision + "\n", encoding="ascii")
    archive = shutil.make_archive(str(output / name), format_name, temp, name)
    extracted = Path(temp) / "check"
    shutil.unpack_archive(archive, extracted)
    package = extracted / name
    actual = subprocess.check_output([package / binary, "--version"], text=True).strip()
    if actual != f"bis {version}" or (package / "REVISION").read_text().strip() != revision:
        raise SystemExit("Version or revision mismatch")
    subprocess.run([package / binary, "--config", "examples/reporting-workflow.yaml", "--validate"], cwd=package, check=True)
    subprocess.run([sys.executable, "examples/first_run.py"], cwd=package, check=True)
    subprocess.run([sys.executable, "examples/business_rules.py"], cwd=package, check=True)
    subprocess.run([sys.executable, "examples/transforms.py"], cwd=package, check=True)
    subprocess.run([sys.executable, "examples/fees.py"], cwd=package, check=True)
    subprocess.run([sys.executable, "examples/portable.py"], cwd=package, check=True)
    subprocess.run(["node", root / "tests/dashboard.cjs"], cwd=package, check=True)
    print(archive, revision)
