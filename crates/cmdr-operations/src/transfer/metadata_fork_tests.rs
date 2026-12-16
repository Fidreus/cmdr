//! The chunked copy keeps a file's resource fork whole, however large: one past the 4 KiB the
//! `xattr` crate's read stops at, and one past the threshold the copy streams instead of holding
//! (`cmdr_fs::metadata::LocalCarried`). Both were first seen red: the first landed as its
//! first 4,096 bytes (#410). The rest of the per-class matrix is `metadata_matrix_tests.rs`.

#[cfg(target_os = "macos")]
mod macos {
    use std::path::Path;
    use std::time::Duration;

    use cmdr_fs::metadata::FORK_STREAM_THRESHOLD;
    use cmdr_fs::testing::metadata_fixture::{
        MetadataFixture, RESOURCE_FORK_XATTR, mode, modified_secs, resource_fork, set_xattr, xattrs,
    };

    use crate::host::Announced;
    use crate::overwrite::PostLanding;
    use crate::testing::TestOperations;
    use crate::transfer::copy_strategy::{LocalCopyStrategy, copy_file_using};

    /// `source` copied by the chunked arm into `dst/` beside it, on one APFS volume.
    fn copy_chunked(fixture: &MetadataFixture, source: &Path) -> std::path::PathBuf {
        let engine = TestOperations::new();
        let dst = fixture.join("dst");
        std::fs::create_dir_all(&dst).expect("create dst");
        let dest = dst.join(source.file_name().expect("a file name"));
        let state = std::sync::Arc::new(engine.new_operation_state(Duration::from_millis(50)));
        copy_file_using(
            LocalCopyStrategy::Chunked,
            &state,
            source,
            Announced::assumed(&dest),
            false,
            PostLanding::Apply,
            None,
        )
        .expect("the copy lands");
        dest
    }

    /// A resource fork of `len` bytes, each telling its offset apart, set on `source`.
    fn with_fork(source: &Path, len: usize) -> Vec<u8> {
        let fork: Vec<u8> = (0..len)
            .map(|i| u8::try_from((i * 31 + i / 4096) % 251).expect("< 251"))
            .collect();
        set_xattr(source, RESOURCE_FORK_XATTR, &fork);
        fork
    }

    #[test]
    fn a_chunked_copy_keeps_a_resource_fork_past_4_kib_whole() {
        let fixture = MetadataFixture::new("fork_chunked_past_4k");
        let source = fixture.rich_file("f.txt");
        let fork = with_fork(&source, 100_000);

        let dest = copy_chunked(&fixture, &source);

        assert!(resource_fork(&dest) == fork, "the fork, byte for byte");
        assert_eq!(xattrs(&dest).len(), xattrs(&source).len());
    }

    /// The copy never holds this fork whole; it lands byte-identical beside the xattrs read
    /// whole, and the mode and dates still go on after it.
    #[test]
    fn a_chunked_copy_streams_a_resource_fork_too_large_to_hold() {
        let fixture = MetadataFixture::new("fork_chunked_large");
        let source = fixture.rich_file("f.txt");
        let threshold = usize::try_from(FORK_STREAM_THRESHOLD).expect("fits");
        let fork = with_fork(&source, threshold + (3 << 19));

        let dest = copy_chunked(&fixture, &source);

        assert!(resource_fork(&dest) == fork, "the fork, byte for byte");
        assert_eq!(xattrs(&dest).len(), xattrs(&source).len());
        assert_eq!(mode(&dest), 0o750);
        // Setting the source's fork bumped ITS mtime, so the copy matches the source, not the
        // fixture's date.
        assert_eq!(
            modified_secs(&dest),
            modified_secs(&source),
            "the dates go on after the fork"
        );
    }
}
