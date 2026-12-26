//! [`plain_volume_answers!`](crate::plain_volume_answers): the guarding `Volume` answers, spelled
//! out by a test double that has nothing special to say about them.

/// Writes the named `Volume` methods the way a plain test double answers them.
///
/// The trait's guarding methods (the ones a delete, a replace, or an overwrite rests on) have no
/// default, so every volume says its answer. A double lists the ones it doesn't care about, and a
/// new guarding method stops it from building until somebody has read it:
///
/// ```text
/// impl Volume for Scripted {
///     cmdr_fs::plain_volume_answers!(delete_directory);
///     fn name(&self) -> &str { "Scripted" }
/// }
/// ```
///
/// ❌ Test doubles only (the `testing` feature): a real kind of drive answers from its own code or
/// protocol. A double that wraps a volume forwards to it instead, so it can't hide what the inner
/// one says.
#[macro_export]
macro_rules! plain_volume_answers {
    ($($method:ident),* $(,)?) => { $( $crate::plain_volume_answers!(@one $method); )* };

    // Through the double's own `delete`, so one that counts or refuses deletes hears a folder's too.
    (@one delete_directory) => {
        fn delete_directory<'a>(
            &'a self,
            path: &'a $crate::app_path::AppPath,
            cancel: Option<&'a $crate::volume::CancellationToken>,
        ) -> ::std::pin::Pin<
            Box<dyn ::std::future::Future<Output = Result<(), $crate::volume::VolumeError>> + Send + 'a>,
        > {
            $crate::volume::Volume::delete_with_cancel(self, path, cancel)
        }
    };
    (@one resolved_path) => {
        fn resolved_path<'a>(
            &'a self,
            _path: &'a $crate::app_path::AppPath,
        ) -> ::std::pin::Pin<Box<dyn ::std::future::Future<Output = $crate::volume::RealPath> + Send + 'a>> {
            Box::pin(async { $crate::volume::RealPath::CantSay })
        }
    };
}
