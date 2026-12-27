use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

use super::{Builder, Runtime, run_on};

fn runtime() -> Runtime {
    Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("a runtime builds")
}

/// A socket belongs to the runtime that dialed it, so one dialed through
/// `run_on` outlives the runtime that asked for it.
#[test]
fn a_socket_dialed_through_it_outlives_the_runtime_that_asked() {
    let host = runtime();
    let listener = host.block_on(TcpListener::bind("127.0.0.1:0")).expect("binds");
    let address = listener.local_addr().expect("bound");
    host.spawn(async move {
        let (mut peer, _) = listener.accept().await.expect("accepts");
        let mut byte = [0u8; 1];
        peer.read_exact(&mut byte).await.expect("reads");
        peer.write_all(&byte).await.expect("answers");
    });

    let turn = runtime();
    let mut socket = turn
        .block_on(run_on(host.handle().clone(), TcpStream::connect(address)))
        .expect("connects");
    drop(turn);

    let answered = runtime().block_on(async {
        socket.write_all(b"x").await.expect("sends");
        let mut byte = [0u8; 1];
        tokio::time::timeout(Duration::from_secs(10), socket.read_exact(&mut byte))
            .await
            .expect("answers in time")
            .expect("reads");
        byte
    });
    assert_eq!(&answered, b"x");
}

/// What a protocol crate spawns by itself inside the dial lands on the host's
/// runtime too.
#[test]
fn a_task_spawned_inside_it_outlives_the_runtime_that_asked() {
    let host = runtime();
    let turn = runtime();
    let (ask, asked) = oneshot::channel::<()>();
    let (answer, answered) = oneshot::channel::<()>();
    turn.block_on(run_on(host.handle().clone(), async move {
        tokio::spawn(async move {
            let _ = asked.await;
            let _ = answer.send(());
        });
    }));
    drop(turn);

    ask.send(()).expect("the task still runs");
    host.block_on(answered).expect("and answers");
}

/// Calling work off drops it, and what it holds may say goodbye from its `Drop`: smb2 spawns the
/// CLOSE of a file still open. That goodbye outlives the caller too.
#[test]
fn what_a_dropped_call_spawns_lands_on_the_hosts_runtime() {
    struct Goodbye(Option<oneshot::Sender<tokio::runtime::Id>>);
    impl Drop for Goodbye {
        fn drop(&mut self) {
            let said = self.0.take().expect("drops once");
            tokio::spawn(async move {
                let _ = said.send(tokio::runtime::Handle::current().id());
            });
        }
    }
    let (host, turn) = (runtime(), runtime());
    let (said, heard) = oneshot::channel();
    let open = Goodbye(Some(said));
    turn.block_on(async {
        let call = run_on(host.handle().clone(), async move {
            let _open = open;
            std::future::pending::<()>().await;
        });
        let _ = tokio::time::timeout(Duration::from_millis(1), call).await;
    });
    drop(turn);

    assert_eq!(host.block_on(heard), Ok(host.handle().id()));
}

/// Dropping it is the cancel: nothing of the work goes on, and nobody waits for that.
#[test]
fn dropping_it_ends_the_work_at_once() {
    let (host, turn) = (runtime(), runtime());
    let (held, mut let_go) = oneshot::channel::<()>();
    turn.block_on(async {
        let mut call = Box::pin(run_on(host.handle().clone(), async move {
            let _held = held;
            std::future::pending::<()>().await;
        }));
        assert!(futures_util::poll!(&mut call).is_pending());
        drop(call);
        assert_eq!(let_go.try_recv(), Err(oneshot::error::TryRecvError::Closed));
    });
}

/// One call inside another, on two hosts, and a panic in the inner one: the caller's runtime is
/// the ambient one again after each.
#[test]
fn nesting_and_a_panic_leave_the_callers_runtime_as_it_was() {
    use futures_util::FutureExt;
    let (outer, inner, turn) = (runtime(), runtime(), runtime());
    let id = || tokio::runtime::Handle::current().id();
    turn.block_on(async {
        let seen = run_on(outer.handle().clone(), async {
            let before = id();
            let within = run_on(inner.handle().clone(), async { id() }).await;
            let panicked = std::panic::AssertUnwindSafe(run_on(inner.handle().clone(), async { panic!("on purpose") }))
                .catch_unwind()
                .await;
            assert!(panicked.is_err());
            (before, within, id())
        })
        .await;
        assert_eq!(seen, (outer.handle().id(), inner.handle().id(), outer.handle().id()));
        assert_eq!(id(), turn.handle().id());
    });
}
