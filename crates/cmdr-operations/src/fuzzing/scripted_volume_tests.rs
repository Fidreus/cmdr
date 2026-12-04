//! [`ScriptedVolume`] records every async call once, with its paths and
//! thread, in one trace both sides share, and answers as its inner volume does.

use std::future::Future;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::Arc;

use cmdr_fs::app_path;
use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::volume::{InMemoryVolume, ServerCopyProgress, Volume, WriteMode};

use super::{CallTrace, ScriptedVolume, Side};
use crate::transfer::capability_answers_test_support::answers_of;

fn store() -> Arc<InMemoryVolume> {
    Arc::new(InMemoryVolume::new("test_side_a").with_copy_within())
}

/// A server copy nobody watches.
struct Silent;

impl ServerCopyProgress for Silent {
    fn advanced(&self, _done: u64, _total: u64) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    fn checkpoint(&self) -> Pin<Box<dyn Future<Output = ControlFlow<()>> + Send + '_>> {
        Box::pin(async { ControlFlow::Continue(()) })
    }
}

fn methods(trace: &CallTrace) -> Vec<(Side, &'static str, Vec<AppPathBuf>)> {
    trace
        .calls()
        .into_iter()
        .map(|call| (call.side, call.method, call.paths))
        .collect()
}

#[tokio::test]
async fn every_async_call_lands_in_the_shared_trace_once_with_its_paths() {
    let trace = Arc::new(CallTrace::default());
    let a = ScriptedVolume::wrap(store(), Side::A, Arc::clone(&trace));
    let b = ScriptedVolume::wrap(store(), Side::B, Arc::clone(&trace));

    a.create_file(app_path!("/one.bin"), b"test_bytes_1").await.unwrap();
    b.create_directory(app_path!("/album")).await.unwrap();
    a.rename(app_path!("/one.bin"), app_path!("/two.bin"), false)
        .await
        .unwrap();
    // A derived method is the engine's one call, however the inner volume
    // builds it.
    let deleted = a.delete_files(&[app_path!("/two.bin").to_owned()]).await;
    assert!(deleted.iter().all(Result::is_ok));
    // Sync capability getters carry no I/O and stay out.
    let _ = (
        a.supports_copy_within(),
        a.max_concurrent_ops(),
        a.operations_are_local(),
    );

    assert_eq!(
        methods(&trace),
        vec![
            (Side::A, "create_file", vec![app_path!("/one.bin").to_owned()]),
            (Side::B, "create_directory", vec![app_path!("/album").to_owned()]),
            (
                Side::A,
                "rename",
                vec![app_path!("/one.bin").to_owned(), app_path!("/two.bin").to_owned(),]
            ),
            (Side::A, "delete_files", vec![app_path!("/two.bin").to_owned()]),
        ]
    );
    let here = std::thread::current().id();
    assert!(trace.calls().iter().all(|call| call.thread == here));
}

#[tokio::test]
async fn a_server_copy_through_the_wrapper_is_traced_and_still_runs_on_the_server() {
    let trace = Arc::new(CallTrace::default());
    let inner = store();
    let volume = ScriptedVolume::wrap(Arc::clone(&inner) as Arc<dyn Volume>, Side::A, Arc::clone(&trace));
    volume
        .create_file(app_path!("/one.bin"), b"test_bytes_1")
        .await
        .unwrap();

    assert!(volume.may_copy_on_server_from(volume.as_ref()));
    volume
        .copy_on_server(
            volume.as_ref(),
            app_path!("/one.bin"),
            app_path!("/copy.bin"),
            WriteMode::CreateOrReplace,
            &Silent,
        )
        .await
        .unwrap();

    assert_eq!(inner.server_copies(), 1);
    assert_eq!(
        methods(&trace).last(),
        Some(&(
            Side::A,
            "copy_on_server",
            vec![app_path!("/one.bin").to_owned(), app_path!("/copy.bin").to_owned(),]
        ))
    );
}

#[tokio::test]
async fn the_wrapper_answers_every_capability_as_its_inner_volume() {
    let inner = store();
    let volume = ScriptedVolume::wrap(
        Arc::clone(&inner) as Arc<dyn Volume>,
        Side::A,
        Arc::new(CallTrace::default()),
    );
    assert_eq!(answers_of(volume.as_ref()).await, answers_of(inner.as_ref()).await);
    assert_eq!(volume.lane_key(), inner.lane_key());
    assert_eq!(volume.connection_state(), inner.connection_state());
}
