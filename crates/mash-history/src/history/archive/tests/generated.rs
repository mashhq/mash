use super::*;
use mash_ingest::ingestion::{Command, Upload};
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(6))]
    #[test]
    #[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
    fn postgres_archive_generated_unicode_messages_preserve_unknown_coverage(texts in prop::collection::vec("[^\\x00]{0,80}",1..12)) {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let (store,source,target,dir)=fixture().await;
            let messages=texts.iter().enumerate().map(|(index,text)| {
                let mut row=message(&format!("message-{index}"),i64::try_from(index).unwrap(),Role::User);
                row.content=text.clone();
                row.projection=text.clone();
                row
            }).collect::<Vec<_>>();
            let mut transaction=store.write(&source).await.unwrap();
            crate::history::replace_chat(&mut transaction,&source,&chat(),&messages).await.unwrap();
            transaction.commit().await.unwrap();
            let path=dir.path().join("source.ndjson");
            let manifest=store.export_archive(&source,&path).await.unwrap();
            store.import_archive(&target,&protocol::Import { operation_id:"restore".into(),digest:manifest.digest },&path).await.unwrap();
            crate::history::tests::message_analytics::assert_projection(&store, &target).await;
            let restored=store.chat_messages(&target,"chat").await.unwrap();
            prop_assert_eq!(restored.iter().map(|message|message.content.clone()).collect::<Vec<_>>(),texts);
            prop_assert!(store.head(&target).await.unwrap().unwrap().source_coverage.is_none());
            // A complete scan of another provider supplies no evidence about
            // the unknown historical Codex capture retained by this archive.
            for (index,command) in [Command::StartScan { scan:"unrelated".into(),provider:crate::provider::Provider::ClaudeCode,interpretation_version:mash_ingest::certificate::interpretation_version(crate::provider::Provider::ClaudeCode),authoritative:true,cutoff_modified_ns:None,selection:mash_ingest::ingestion::Selection::Everything },Command::FinishScan { scan:"unrelated".into(),complete:true }].into_iter().enumerate() {
                store.ingest(&target,&Upload::new("new-installation".into(),index as u64+1,command).unwrap()).await.unwrap();
            }
            prop_assert_eq!(store.head(&target).await.unwrap().unwrap().source_coverage.unwrap().completeness,mash_ingest::certificate::Completeness::Incomplete);
            clean(&store,&target).await;
            Ok(())
        })?;
    }
}
