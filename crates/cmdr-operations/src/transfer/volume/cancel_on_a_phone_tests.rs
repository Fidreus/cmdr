//! A canceled copy to a phone takes back what it wrote, and the phone answers a stat from what it remembered
//! of the folder. The file itself is asked, for somebody may have saved it a moment ago.

use std::sync::Arc;

use cmdr_fs::app_path;
use cmdr_fs::volume::{InMemoryVolume, Volume};
use cmdr_operation_log::types::OperationId;

use super::cleanup::volume_rollback_with_progress;
use crate::event_sinks::CollectorEventSink;
use crate::ledger::WrittenFile;
use crate::remembering_phone_test_support::RememberingPhone;
use crate::state::WindDown;
use crate::testing::TestOperations;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rollback_on_a_phone_keeps_a_file_saved_a_moment_ago() {
    let (saved, copied) = (app_path!("/album/saved.jpg"), app_path!("/album/copied.jpg"));
    let inner = Arc::new(InMemoryVolume::new("Phone"));
    inner.create_directory(app_path!("/album")).await.expect("mkdir");
    for path in [saved, copied] {
        inner.create_file(path, b"payload").await.expect("copied");
    }
    let phone = RememberingPhone::over(Arc::clone(&inner));
    phone.remember(app_path!("/album")).await;
    inner.replace_file_from_outside(saved, b"edited on the phone".to_vec(), 5);
    // The newest goes first, and takes what the phone remembers of the folder along.
    let mut ledger = [copied, saved]
        .map(|path| WrittenFile::volume_at(path.to_owned(), 7))
        .to_vec();
    let engine = TestOperations::new();
    let state = Arc::new(engine.new_operation_state(std::time::Duration::ZERO));

    let volume: Arc<dyn Volume> = phone;
    volume_rollback_with_progress(
        &volume,
        &mut ledger,
        &[],
        &CollectorEventSink::new(),
        &OperationId::from_wire("cancel-on-a-phone"),
        &WindDown::of(&state),
        2,
        14,
        2,
        14,
    )
    .await;

    assert!(inner.exists(saved).await);
    assert!(!inner.exists(copied).await);
}
