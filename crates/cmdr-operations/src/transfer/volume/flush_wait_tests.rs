//! A streamed write that says its destination is committing (SMB's FLUSH
//! checkpoint, `StreamWriteProgress::flushing`) puts its task in
//! `FlushingDestination`, so a stall there blames the destination, and its next
//! plain report puts the task back to `Streaming` (ERR-Z3MBR: a slow NAS took
//! 15–22 s per checkpoint, and the notice said `copy/slow/unknown`).

use cmdr_operation_log::types::OperationId;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::copy::copy_volumes_with_progress;
use super::faulty_volume::forward_volume_methods;
use crate::event_sinks::CollectorEventSink;
use crate::testing::TestOperations;
use crate::transfer::transfer_probe::{TaskPhase, current_task_phase};
use crate::types::VolumeCopyConfig;
use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::{
    InMemoryVolume, StreamLength, StreamWriteProgress, StreamWritten, Volume, VolumeError, WriteMode,
};

/// A destination that reports a flush before it writes, then a plain report,
/// and notes the task's phase after each.
struct FlushingDest {
    inner: Arc<InMemoryVolume>,
    phases: Mutex<Vec<Option<TaskPhase>>>,
}

impl Volume for FlushingDest {
    forward_volume_methods!(
        inner => name, root, lane_key, list_directory, get_metadata, exists, is_directory, create_file,
        create_directory, create_directory_all, delete, rename, get_space_info, supports_streaming, supports_export,
        create_directory_errors_on_existing_dir, scan_for_copy, scan_for_copy_batch, open_read_stream,
        supports_unknown_length_writes, write_is_single_shot, delete_directory, resolved_path, backend_kind,
        links_land_last, listings_end_early, node_identity, reached_node, supports_local_fs_access, tells_links_apart,
        undecided_folder, unlisted_files, flush_writes, unknown_length_files,
    );

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn write_from_stream<'a>(
        &'a self,
        dest: &'a AppPath,
        mode: WriteMode,
        length: StreamLength,
        stream: Box<dyn cmdr_fs::volume::VolumeReadStream>,
        on_progress: &'a (dyn Fn(StreamWriteProgress) -> std::ops::ControlFlow<()> + Sync),
    ) -> Pin<Box<dyn Future<Output = Result<StreamWritten, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let _ = on_progress(StreamWriteProgress::new(0, length).as_flushing());
            self.phases.lock().unwrap().push(current_task_phase());
            let _ = on_progress(StreamWriteProgress::new(0, length));
            self.phases.lock().unwrap().push(current_task_phase());
            self.inner
                .write_from_stream(dest, mode, length, stream, on_progress)
                .await
        })
    }
}

#[tokio::test]
async fn a_flush_report_parks_the_task_on_the_destination_until_the_next_report() {
    let engine = TestOperations::new();
    let source: Arc<dyn Volume> = Arc::new(InMemoryVolume::new("Source").with_space_info(10_000_000, 10_000_000));
    source
        .create_file(cmdr_fs::app_path!("/big.bin"), &[7_u8; 4_096])
        .await
        .expect("seed file");
    let dest = Arc::new(FlushingDest {
        inner: Arc::new(InMemoryVolume::new("Dest").with_space_info(10_000_000, 10_000_000)),
        phases: Mutex::new(Vec::new()),
    });

    let state = Arc::new(engine.new_operation_state(Duration::from_millis(50)));
    let result = copy_volumes_with_progress(
        Arc::new(CollectorEventSink::new()),
        &OperationId::from_wire("flush-wait"),
        &state,
        source,
        &crate::testing::app_paths_of(&[PathBuf::from("/big.bin")]),
        Arc::clone(&dest) as Arc<dyn Volume>,
        &crate::testing::app_path_of(Path::new("/out")),
        &VolumeCopyConfig::default(),
    )
    .await;
    assert!(result.is_ok(), "the copy must succeed, got {result:?}");

    assert_eq!(
        *dest.phases.lock().unwrap(),
        vec![Some(TaskPhase::FlushingDestination), Some(TaskPhase::Streaming)],
        "a flush waits on the destination, and the next report streams again"
    );
}
