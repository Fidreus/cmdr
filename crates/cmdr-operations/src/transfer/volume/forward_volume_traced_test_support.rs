//! What `forward_volume_methods!`' `traced by` shape names at run time: the
//! argument and answer probes it picks by type, and the [`Firing`] a hook
//! answers with. Only the fuzzing harness traces, so this is its build's.

/// One argument of a traced call, wrapped so [`TracesPaths`] (a path-typed
/// argument) wins over [`TracesNothing`] (everything else) by autoref: the
/// `traced by` shape's `(&TracedArg(&arg)).paths_into(..)` finds the first at
/// the receiver's own type and falls back to the second one reference up.
/// Only the fuzzing harness traces, so the three are its build's.
pub(crate) struct TracedArg<'r, T>(pub(crate) &'r T);

/// A path-typed argument's paths, for a traced call.
pub(crate) trait TracesPaths {
    /// Appends this argument's paths to `into`.
    fn paths_into(&self, into: &mut Vec<cmdr_fs::app_path::AppPathBuf>);
}

impl TracesPaths for TracedArg<'_, &cmdr_fs::app_path::AppPath> {
    fn paths_into(&self, into: &mut Vec<cmdr_fs::app_path::AppPathBuf>) {
        into.push(<cmdr_fs::app_path::AppPath as ToOwned>::to_owned(self.0));
    }
}

impl TracesPaths for TracedArg<'_, &[cmdr_fs::app_path::AppPathBuf]> {
    fn paths_into(&self, into: &mut Vec<cmdr_fs::app_path::AppPathBuf>) {
        into.extend(self.0.iter().cloned());
    }
}

/// Every other argument: no path.
pub(crate) trait TracesNothing {
    /// Appends nothing.
    fn paths_into(&self, _into: &mut Vec<cmdr_fs::app_path::AppPathBuf>) {}
}

impl<T> TracesNothing for &TracedArg<'_, T> {}

/// What a `traced by` hook answers for one call: by default, forward it.
// DEFAULT-OK: the default firing is "forward the call untouched", the hook's ordinary answer.
#[derive(Default)]
pub(crate) struct Firing {
    /// Answer the call with this error instead of calling the inner volume.
    /// The shape only takes it on a fallible call (the hook is told which).
    pub(crate) fail: Option<cmdr_fs::volume::VolumeError>,
    /// Runs once the inner call has returned, before its answer goes back.
    pub(crate) after: Option<AfterCall>,
}

/// Work a [`Firing`] runs after its call.
pub(crate) type AfterCall = std::pin::Pin<Box<dyn Future<Output = ()> + Send>>;

/// A boxed `Volume` future.
type VolumeFuture<'a, T> = std::pin::Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// `call`, then `after` once it has returned.
pub(crate) fn then_after<'a, T: Send + 'a>(call: VolumeFuture<'a, T>, after: Option<AfterCall>) -> VolumeFuture<'a, T> {
    match after {
        None => call,
        Some(after) => Box::pin(async move {
            let answer = call.await;
            after.await;
            answer
        }),
    }
}

/// A fallible call under `firing`: its error, or `call` and then its `after`.
pub(crate) fn fire_on_result<'a, T: Send + 'a>(
    firing: Firing,
    call: impl FnOnce() -> VolumeFuture<'a, Result<T, cmdr_fs::volume::VolumeError>>,
) -> VolumeFuture<'a, Result<T, cmdr_fs::volume::VolumeError>> {
    match firing.fail {
        Some(error) => Box::pin(std::future::ready(Err(error))),
        None => then_after(call(), firing.after),
    }
}

/// A traced call's output type, so [`FailsWithError`] (a `Result` carrying a
/// `VolumeError`) wins over [`CannotFail`] (every other answer) by autoref,
/// as [`TracedArg`]'s traits do.
pub(crate) struct FaultProbe<T>(std::marker::PhantomData<fn() -> T>);

impl<T> FaultProbe<T> {
    pub(crate) fn new() -> Self {
        Self(std::marker::PhantomData)
    }
}

/// An answer that can carry a `VolumeError`.
pub(crate) trait FailsWithError {
    /// The call's answer.
    type Answer;
    /// `true`: a fault can fire here.
    fn fallible(&self) -> bool {
        true
    }
    /// The answer that reports `error`.
    fn answer(&self, error: cmdr_fs::volume::VolumeError) -> Option<Self::Answer>;
}

impl<T> FailsWithError for FaultProbe<Result<T, cmdr_fs::volume::VolumeError>> {
    type Answer = Result<T, cmdr_fs::volume::VolumeError>;
    fn answer(&self, error: cmdr_fs::volume::VolumeError) -> Option<Self::Answer> {
        Some(Err(error))
    }
}

/// An attributes write: a fault is the volume's refusal, the item left untouched (the
/// wrapper answers before the inner volume runs).
impl FailsWithError for FaultProbe<Result<cmdr_fs::metadata::AttributeState, cmdr_fs::metadata::AttributeWriteError>> {
    type Answer = Result<cmdr_fs::metadata::AttributeState, cmdr_fs::metadata::AttributeWriteError>;
    fn answer(&self, error: cmdr_fs::volume::VolumeError) -> Option<Self::Answer> {
        Some(Err(cmdr_fs::metadata::AttributeWriteError::untouched(
            cmdr_fs::metadata::AttributeRefusal::Volume(error),
        )))
    }
}

/// Every other answer (`bool`, `()`, a `Presence`): no fault fires there.
pub(crate) trait CannotFail {
    /// The call's answer.
    type Answer;
    /// `false`: no fault can fire here.
    fn fallible(&self) -> bool {
        false
    }
    /// None: the call forwards.
    fn answer(&self, _error: cmdr_fs::volume::VolumeError) -> Option<Self::Answer> {
        None
    }
}

impl<T> CannotFail for &FaultProbe<T> {
    type Answer = T;
}
