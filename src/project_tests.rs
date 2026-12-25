use super::*;
use crate::{catalog::Catalog, storage::Store};
use std::sync::Arc;
const PIN: &str = "fees@1:06102c2c0d7bea63a6bd2723bbfa633c8b2bf59b721dc30ef2e50beb242a7e39";
const PLAN: &str = "tests/reporting.yaml";

fn sample() -> Project {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    Project::init(&root).unwrap();
    Project::open(&root).unwrap()
}

#[test]
fn format_one_golden_and_untrusted_members() {
    let project = sample();
    let bytes = files::archive(&project.files).unwrap();
    assert_eq!(
        crate::access::fingerprint(&bytes),
        "c40a30153d2860ee837a4b4cb62bd9b3ff926c578f5cfaf4dfcd3a83cf77e113"
    );
    assert_eq!(Project::import(&bytes).unwrap().files, project.files);
    let mut extra = bytes.clone();
    extra.extend_from_slice(b"hidden");
    assert!(Project::import(&extra).is_err());
    assert!(Project::import(&bytes[..bytes.len() - 1]).is_err());
    assert!(Project::import(&vec![0; MAX_BYTES + 1]).is_err());
    let mut changed = project.files.clone();
    changed.insert("../other".into(), "hidden".into());
    assert!(Project::import(&files::archive(&changed).unwrap()).is_err());
    for name in project.files.keys() {
        let mut bad = project.files.clone();
        bad.get_mut(name).unwrap().push(' ');
        assert!(Project::build(bad.clone(), false).is_err(), "{name}");
        bad.remove(name);
        assert!(Project::build(bad, false).is_err(), "{name}");
    }
}

#[test]
fn reject_paths_approvals_and_changed_semantics_even_when_relocked() {
    let project = sample();
    for path in [
        "../other.yaml",
        "/etc/file.yaml",
        r"C:\a.yaml",
        "scenarios/../a.yaml",
        "scenarios/com1.yaml",
        "scenarios/a:b.yaml",
        "scenarios/A.yaml",
        "scenarios/a.bis",
        "scenarios/.yaml",
    ] {
        let mut files = project.files.clone();
        let data = files.remove(&project.manifest.scenario).unwrap();
        files.insert(path.into(), data);
        files.insert(
            "bis.yaml".into(),
            files["bis.yaml"].replace(&project.manifest.scenario, path),
        );
        assert!(Project::build(files, true).is_err(), "{path}");
    }
    for (name, old, new) in [
        ("bis.yaml", "format: 1", "format: 2"),
        ("bis.yaml", "format: 1", "format: 1\napprovals: []"),
        (
            "bis.yaml",
            PLAN,
            "tests/reporting.yaml, tests/reporting.yaml",
        ),
        ("scripts/fees-v1.bis", "fees@1", "fees@2"),
        ("contracts/reporting.yaml", "3.0.4", "2.0.0"),
        ("fixtures/ordinary.json", "currency", "password"),
        ("verification/history.json", "expectations", "invalid"),
        ("scenarios/reporting.yaml", "virtual", "real"),
        (
            "scenarios/reporting.yaml",
            "status: 201",
            "delay_ms: 5, status: 201",
        ),
        (PLAN, "fixtures/ordinary.json", "fixtures/missing.json"),
        (PLAN, "path: /reports", "path: //host"),
        (PLAN, "queue: reporting", "queue: missing"),
        (PLAN, "verify:", "unexpected:"),
    ] {
        let mut files = project.files.clone();
        assert!(files[name].contains(old));
        files.insert(name.into(), files[name].replace(old, new));
        assert!(Project::build(files, true).is_err(), "{name}: {old}");
    }
    let mut oversized = project.files;
    oversized.insert("README.md".into(), "x".repeat(256 * 1024));
    assert!(Project::build(oversized, true).is_err());
}

#[test]
fn lock_is_explicit_atomic_and_normalizes_checkouts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    Project::init(&root).unwrap();
    let manifest = root.join("bis.yaml");
    let source = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, source.replace('\n', "\r\n")).unwrap();
    let project = Project::open(&root).unwrap();
    fs::write(
        &manifest,
        source.replace("fixtures/ordinary.json", "fixtures/missing.json"),
    )
    .unwrap();
    assert!(Project::lock(&root).is_err());
    assert_eq!(
        fs::read_to_string(root.join("bis.lock")).unwrap(),
        project.files["bis.lock"]
    );
    fs::write(&manifest, source).unwrap();
    fs::write(root.join("README.md"), "Updated instructions").unwrap();
    assert!(Project::open(&root).is_err());
    Project::lock(&root).unwrap();
    assert!(Project::open(&root).is_ok());
}

#[cfg(unix)]
#[test]
fn refuse_links_even_inside_root() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    Project::init(&root).unwrap();
    fs::rename(root.join("scripts"), root.join("other")).unwrap();
    std::os::unix::fs::symlink("other", root.join("scripts")).unwrap();
    assert!(Project::lock(&root).is_err());
}

#[tokio::test]
async fn plans_are_isolated_and_fail_at_first_different_step() {
    let mut files = sample().files;
    files.insert(
        "bis.yaml".into(),
        files["bis.yaml"].replace(PLAN, "tests/reporting.yaml, tests/again.yaml"),
    );
    files.insert("tests/again.yaml".into(), files[PLAN].clone());
    let project = Project::build(files.clone(), true).unwrap();
    let approved = [PIN.to_owned()];
    assert!(project.test(&[]).await.is_err());
    assert!(project.workspace(&[PIN.into(), PIN.into()], false).is_err());
    let first = project.test(&approved).await.unwrap();
    assert_eq!(first, project.test(&approved).await.unwrap());
    assert_eq!(first["results"][0]["steps"], first["results"][1]["steps"]);
    files.insert(
        "tests/again.yaml".into(),
        files[PLAN].replace("WAIVED", "STANDARD"),
    );
    let bad = Project::build(files, true).unwrap();
    assert!(
        bad.test(&approved)
            .await
            .unwrap_err()
            .contains("again.yaml step 2")
    );
}

#[test]
fn designer_and_sqlite_preserve_dependencies_and_recheck_approval() {
    let project = sample();
    let policy = Policy {
        transforms: project.transforms.clone(),
        ..Policy::default()
    };
    let raw = files::archive(&project.files).unwrap();
    assert!(Project::design_import(&raw, &Policy::default()).is_err());
    let draft = Project::design_import(&raw, &policy).unwrap();
    let input = json!({"document":draft["document"],"project":draft["project"]});
    assert_eq!(
        Project::design_export(input.to_string().as_bytes(), &policy).unwrap(),
        raw
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.db");
    let recover = |policy: Policy| {
        let (store, rows) = Store::open(&path, "test", 32).unwrap();
        Catalog::recover(Arc::new(store), policy, rows.last_revision, rows.catalog)
    };
    let catalog = recover(policy.clone()).unwrap();
    let text = project.catalog_document();
    catalog
        .save(policy.compile(&text).unwrap(), text, 0)
        .unwrap();
    drop(catalog);
    assert!(recover(Policy::default()).is_err());
    let entry = recover(policy.clone())
        .unwrap()
        .get("reporting-fees", Some(1))
        .unwrap();
    let restored = Project::draft(&entry.document).unwrap();
    assert_eq!(restored, input);
    assert_eq!(
        Project::design_export(restored.to_string().as_bytes(), &policy).unwrap(),
        raw
    );
}
