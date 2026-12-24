"""Verify the reviewed main artifacts and stage their original bytes for release."""
from hashlib import sha256
from io import BytesIO
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tomllib
import zipfile


def require(condition, message):
    if not condition:
        raise ValueError(message)


def gate(version, tag, reviewed, approval, head, main, remote_tag, run):
    require(tag == f"v{version}" and approval == f"publish-{tag}", "missing release approval")
    require(len(reviewed) == 40 and reviewed == head == main == remote_tag == run["head_sha"],
            "reviewed revision changed")
    require(run["event"] == "push" and run["head_branch"] == "main"
            and run["path"] == ".github/workflows/ci.yml"
            and run["status"] == "completed" and run["conclusion"] == "success",
            "expected successful main Rust checks")


def unwrap(outer, digest, version, system, revision):
    require("sha256:" + sha256(outer).hexdigest() == digest, "Actions digest mismatch")
    base = f"bis-{version}-{system}-x86_64"
    file = base + (".zip" if system == "windows" else ".tar.gz")
    with zipfile.ZipFile(BytesIO(outer)) as artifact:
        require(artifact.namelist() == [file], "unexpected artifact contents")
        package = artifact.read(file)
    member = base + "/REVISION"
    if system == "windows":
        with zipfile.ZipFile(BytesIO(package)) as archive:
            recorded = archive.read(member)
    else:
        with tarfile.open(fileobj=BytesIO(package), mode="r:gz") as archive:
            recorded = archive.extractfile(member).read()
    require(recorded.decode("ascii").strip() == revision, "embedded revision mismatch")
    return file, package


def api(path, binary=False):
    args = ["gh", "api", f"repos/{os.environ['GITHUB_REPOSITORY']}/{path}"]
    if binary and path.startswith("releases/assets/"):
        args += ["-H", "Accept: application/octet-stream"]
    result = subprocess.check_output(args)
    return result if binary else json.loads(result)


def verify():
    env = os.environ
    run_id = int(env["CHECK_RUN"])
    version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]
    tag = env["GITHUB_REF_NAME"]
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    run = api(f"actions/runs/{run_id}")
    gate(version, tag, env["REVIEWED"], env["APPROVAL"], head,
         api("branches/main")["commit"]["sha"], api(f"commits/{tag}")["sha"], run)
    return run_id, version, tag, head


def prepare():
    run_id, version, tag, head = verify()
    artifacts = api(f"actions/runs/{run_id}/artifacts")
    require(artifacts["total_count"] == 2, "expected two hosted artifacts")
    by_name = {item["name"]: item for item in artifacts["artifacts"]}
    output = Path("target/reviewed")
    output.mkdir(parents=True)
    lines = []
    for system in ("Windows", "Linux"):
        item = by_name[f"bis-{system}-x86_64"]
        require(not item["expired"], "artifact expired")
        outer = api(f"actions/artifacts/{item['id']}/zip", binary=True)
        name, data = unwrap(outer, item["digest"], version, system.lower(), head)
        (output / name).write_bytes(data)
        lines.append(f"{sha256(data).hexdigest()}  {name}\n")
    sums = "".join(lines).encode("ascii")
    require(sha256(sums).hexdigest() == os.environ["REVIEWED_SUMS"], "reviewed downloads changed")
    (output / "SHA256SUMS").write_bytes(sums)
    base = f"https://github.com/{os.environ['GITHUB_REPOSITORY']}/blob/{tag}/"
    notes = Path(f"docs/releases/{tag}.md").read_text(encoding="utf-8")
    notes = notes.replace("](../../README.md", f"]({base}README.md").replace("](../", f"]({base}docs/")
    Path("target/notes.md").write_text(notes, encoding="utf-8")
    print("Verified", head, *lines)


def check_draft():
    _, _, tag, _ = verify()
    draft = next(r for r in api("releases?per_page=100") if r["tag_name"] == tag)
    require(draft["draft"] and len(draft["assets"]) == 3, "unexpected draft")
    output = Path("target/reviewed")
    files = {path.name: path.read_bytes() for path in output.iterdir()}
    require(sha256(files["SHA256SUMS"]).hexdigest() == os.environ["REVIEWED_SUMS"],
            "checksum file changed")
    for asset in draft["assets"]:
        data = api(f"releases/assets/{asset['id']}", binary=True)
        require(data == files.pop(asset["name"]), "draft download mismatch")
    require(not files, "incomplete draft")


if __name__ == "__main__":
    {"prepare": prepare, "verify": verify, "check-draft": check_draft}[sys.argv[1]]()
