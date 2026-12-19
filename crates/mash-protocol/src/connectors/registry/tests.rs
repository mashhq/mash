use super::*;
use mash_model::provider::ProviderRoots;
use std::fs;

const READER: &str = "#!/bin/sh\nexit 0\n";
const MANIFEST: &str =
    "protocol = 1\n\n[[connectors]]\nid = \"test-reader\"\nexecutable = \"reader.exe\"\n";
const ID: &str = "test-reader";

#[test]
fn staged_install_binds_folders_and_updates_keep_the_pinned_publisher() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let inbox = root.join("inbox");
    let queue = root.join("ingestion");
    let location = inbox.join(ID);
    fs::create_dir(&inbox).unwrap();
    fs::rename(package(root, 1), &location).unwrap();
    fs::write(
        location.join("publisher.pub"),
        include_str!("fixtures/publisher.pub"),
    )
    .unwrap();
    let folders = location.join("source-folders.toml");
    let approved = root.join("approved");
    fs::write(&folders, format!("roots = [{approved:?}]")).unwrap();
    let native = ProviderRoots::new();
    let preview = || {
        super::staged::list(&queue, &inbox, &native)
            .unwrap()
            .packages
            .remove(0)
    };
    let reviewed = preview();
    assert_eq!(reviewed.roots.as_slice(), std::slice::from_ref(&approved));
    let changed = root.join("changed");
    fs::write(&folders, format!("roots = [{changed:?}]")).unwrap();
    let stale = super::staged::apply(&queue, &inbox, &native, ID, &reviewed.review).unwrap_err();
    assert_eq!(stale.error.kind, crate::ErrorKind::Conflict);
    assert_eq!(merge(&queue, BTreeMap::new()).unwrap(), BTreeMap::new());

    fs::write(&folders, format!("roots = [{approved:?}]")).unwrap();
    fs::write(location.join("reader.exe"), b"modified after review").unwrap();
    assert!(super::staged::apply(&queue, &inbox, &native, ID, &reviewed.review).is_err());
    fs::write(location.join("reader.exe"), READER).unwrap();
    super::staged::apply(&queue, &inbox, &native, ID, &reviewed.review).unwrap();
    assert!(super::staged::apply(&queue, &inbox, &native, ID, &reviewed.review).is_err());

    let next = package(root, 2);
    fs::rename(&location, root.join("previous")).unwrap();
    fs::rename(next, &location).unwrap();
    let update = preview();
    assert_eq!(update.installed_revision, Some(1));
    assert_eq!(update.publisher_fingerprint, reviewed.publisher_fingerprint);
    assert_eq!(update.roots.as_slice(), std::slice::from_ref(&approved));
    let installed = super::staged::apply(&queue, &inbox, &native, ID, &update.review).unwrap();
    assert_eq!(installed.revision, 2);
    assert_eq!(installed.roots, [approved]);
}

fn package(root: &Path, revision: u32) -> PathBuf {
    let path = root.join(format!("package-{revision}"));
    fs::create_dir(&path).unwrap();
    let (release, signature) = match revision {
        1 => (
            include_str!("fixtures/package-1.toml"),
            include_str!("fixtures/package-1.toml.minisig"),
        ),
        2 => (
            include_str!("fixtures/package-2.toml"),
            include_str!("fixtures/package-2.toml.minisig"),
        ),
        _ => unreachable!(),
    };
    fs::write(path.join("package.toml"), release).unwrap();
    fs::write(path.join("package.toml.minisig"), signature).unwrap();
    fs::write(path.join("connectors.toml"), MANIFEST).unwrap();
    fs::write(path.join("reader.exe"), READER).unwrap();
    path
}

#[test]
fn install_and_update_require_the_pinned_publisher_and_intact_payload() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let first = package(root, 1);
    let next = package(root, 2);
    let key = root.join("publisher.pub");
    let wrong = root.join("other.pub");
    fs::write(&key, include_str!("fixtures/publisher.pub")).unwrap();
    fs::write(&wrong, include_str!("fixtures/other.pub")).unwrap();
    let queue = root.join("ingestion");
    let source_roots = vec![root.join("history")];
    assert!(install(&queue, &first, &wrong, source_roots.clone()).is_err());
    assert!(merge(&queue, BTreeMap::new()).unwrap().is_empty());
    assert_eq!(
        install(&queue, &first, &key, source_roots.clone())
            .unwrap()
            .revision,
        1
    );
    let installed = |queue: &Path| merge(queue, BTreeMap::new()).unwrap().remove(ID).unwrap();
    let previous = installed(&queue);
    let trust = previous.signed.as_ref().unwrap();
    signed::verify_installed(&previous.package, ID, trust).unwrap();
    assert!(manifest::resolve(ID, &previous).is_ok());

    let signature = next.join("package.toml.minisig");
    fs::write(&signature, include_str!("fixtures/other-2.minisig")).unwrap();
    assert!(update(&queue, ID, &next).is_err());
    assert_eq!(installed(&queue), previous);
    fs::write(signature, include_str!("fixtures/package-2.toml.minisig")).unwrap();
    fs::write(next.join("reader.exe"), "changed contents").unwrap();
    assert!(update(&queue, ID, &next).is_err());
    assert_eq!(installed(&queue), previous);
    fs::write(next.join("reader.exe"), READER).unwrap();
    assert_eq!(update(&queue, ID, &next).unwrap().revision, 2);
    assert!(update(&queue, ID, &first).is_err());
    let current = installed(&queue);
    assert_eq!(current.roots, source_roots);
    assert!(previous.package.join("reader.exe").is_file());
    assert_ne!(previous.package, current.package);
    let trust = current.signed.as_ref().unwrap();
    signed::verify_installed(&current.package, ID, trust).unwrap();
    fs::write(
        current.package.join("unsigned.py"),
        b"# added after install",
    )
    .unwrap();
    assert!(signed::verify_installed(&current.package, ID, trust).is_err());
    fs::remove_file(current.package.join("unsigned.py")).unwrap();
    fs::write(current.package.join("connectors.toml"), "protocol = 1").unwrap();
    assert!(manifest::resolve(ID, &current).is_err());
}

#[test]
fn a_shipped_reader_can_pin_an_independent_package_without_claiming_roots() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let key = root.join("native.pub");
    fs::write(&key, include_str!("fixtures/native.pub")).unwrap();
    let queue = root.join("ingestion");
    for (revision, release, signature) in [
        (
            1,
            include_str!("fixtures/native-1.toml"),
            include_str!("fixtures/native-1.toml.minisig"),
        ),
        (
            2,
            include_str!("fixtures/native-2.toml"),
            include_str!("fixtures/native-2.toml.minisig"),
        ),
    ] {
        let package = root.join(format!("native-{revision}"));
        fs::create_dir(&package).unwrap();
        fs::write(
            package.join("connectors.toml"),
            MANIFEST.replace(ID, "codex"),
        )
        .unwrap();
        fs::write(package.join("reader.exe"), READER).unwrap();
        fs::write(package.join("package.toml"), release).unwrap();
        fs::write(package.join("package.toml.minisig"), signature).unwrap();
        if revision == 1 {
            assert!(install(&queue, &package, &key, vec![root.join("history")]).is_err());
            assert_eq!(
                install(&queue, &package, &key, Vec::new())
                    .unwrap()
                    .revision,
                1
            );
        } else {
            assert_eq!(update(&queue, "codex", &package).unwrap().revision, 2);
        }
    }
    let registry = merge(&queue, BTreeMap::new()).unwrap();
    let reader = &registry["codex"];
    assert_eq!(reader.roots, Vec::<PathBuf>::new());
    assert_eq!(reader.signed.as_ref().unwrap().revision, 2);
    assert_eq!(manifest::resolve("codex", reader).unwrap().id, "codex");
}
