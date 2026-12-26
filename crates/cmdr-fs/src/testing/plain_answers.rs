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
///     cmdr_fs::plain_volume_answers!(plain => delete_directory);
///     fn name(&self) -> &str { "Scripted" }
/// }
/// ```
///
/// ❌ Test doubles only (the `testing` feature): a real kind of drive answers from its own code or
/// protocol. A double that wraps a volume forwards to it instead, so it can't hide what the inner
/// one says.
#[macro_export]
macro_rules! plain_volume_answers {
    (plain => $($method:ident),* $(,)?) => { $( $crate::plain_volume_answers!(@one $method); )* };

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
    (@one listings_end_early) => {
        fn listings_end_early<'a>(&'a self) -> ::std::pin::Pin<Box<dyn ::std::future::Future<Output = bool> + Send + 'a>> {
            Box::pin(async { false })
        }
    };
    (@one unlisted_files) => {
        fn unlisted_files(&self) -> usize {
            0
        }
    };
    (@one tells_links_apart) => {
        fn tells_links_apart<'a>(&'a self) -> ::std::pin::Pin<Box<dyn ::std::future::Future<Output = Result<bool, $crate::volume::VolumeError>> + Send + 'a>> {
            Box::pin(async { Ok(true) })
        }
    };
    (@one undecided_folder) => {
        fn undecided_folder<'a>(&'a self, _picked: &'a [$crate::app_path::AppPathBuf], _go: $crate::volume::FoldersGo) -> ::std::pin::Pin<Box<dyn ::std::future::Future<Output = Result<Option<$crate::volume::FolderTwins>, $crate::volume::VolumeError>> + Send + 'a>> {
            Box::pin(async { Ok(None) })
        }
    };
    (@one links_land_last) => {
        fn links_land_last(&self) -> bool {
            false
        }
    };
    (@one node_identity) => {
        fn node_identity<'a>(&'a self, _path: &'a $crate::app_path::AppPath) -> ::std::pin::Pin<Box<dyn ::std::future::Future<Output = Result<Option<$crate::volume::NodeIdentity>, $crate::volume::VolumeError>> + Send + 'a>> {
            Box::pin(async { Ok(None) })
        }
    };
    (@one reached_node) => {
        fn reached_node<'a>(&'a self, _path: &'a $crate::app_path::AppPath) -> ::std::pin::Pin<Box<dyn ::std::future::Future<Output = Option<$crate::file_identity::FileId>> + Send + 'a>> {
            Box::pin(async { None })
        }
    };
    // A double that names no kind plays a local disk.
    (@one backend_kind) => {
        fn backend_kind(&self) -> $crate::volume::BackendKind {
            $crate::volume::BackendKind::Local
        }
    };
    (@one supports_local_fs_access) => {
        fn supports_local_fs_access(&self) -> bool {
            true
        }
    };
    (@one flush_writes) => {
        fn flush_writes(&self) -> ::std::pin::Pin<Box<dyn ::std::future::Future<Output = Result<$crate::volume::Flushed, $crate::volume::VolumeError>> + Send + '_>> {
            Box::pin(async { Ok($crate::volume::Flushed::ItsWord) })
        }
    };
    (@one unknown_length_files) => {
        fn unknown_length_files<'a>(&'a self, _path: &'a $crate::app_path::AppPath) -> ::std::pin::Pin<Box<dyn ::std::future::Future<Output = usize> + Send + 'a>> {
            Box::pin(async { 0 })
        }
    };
    (@one create_directory_errors_on_existing_dir) => {
        fn create_directory_errors_on_existing_dir(&self) -> bool {
            true
        }
    };
}
