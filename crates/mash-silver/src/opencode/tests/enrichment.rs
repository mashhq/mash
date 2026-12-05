use super::*;
use crate::enrichment::{Evidence, Origin, SourceField};

#[test]
fn native_metadata_origins_preserve_absence_and_detect_mislabelled_fields() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("opencode.db");
    let upstream = fixture(&path);
    upstream
        .execute_batch("UPDATE project SET vcs=NULL; UPDATE session SET directory='';")
        .unwrap();
    let source = discover(&path).unwrap().remove(0).identity;
    let parsed = parse(&source).unwrap().chat.unwrap();
    let evidence = Evidence::capture(&parsed).unwrap();
    assert_eq!(evidence.title, expected().title);
    assert!(parsed.project.is_none() && evidence.project.is_none());
    assert!(parsed.repository.is_none() && evidence.repository.is_none());
    assert!(evidence.is_current_for(Provider::Opencode));
    let mut incorrect = expected();
    incorrect.project = Some(Origin::SourceMetadata {
        field: SourceField::Cwd,
    });
    assert!(incorrect.is_current());
    assert!(!incorrect.is_current_for(Provider::Opencode));
}
