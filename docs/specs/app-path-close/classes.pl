# The close's row classes, for `docs/specs/app-path-gate/cut-decisions.pl` (a hunk's
# `before` and `after` in, `(class, note)` out). The classes and their forms:
# `docs/specs/app-path-close.md` § "The forms". Run from the repo root:
#   perl docs/specs/app-path-gate/cut-decisions.pl <base> docs/specs/app-path-close/classes.pl <file>... > waveN-decisions.tsv
use strict;
use warnings;

our $classify = sub {
    my ($before, $after) = @_;
    my @rules = (
        # Wave 3b, the preview store's typed keys.
        [qr/take_cached_transfer_scan_at|take_cached_scan_result|take_cached_delete_scan|take_cached_transfer_scan|from_volume_batch|from_local_walk|per_path|seed_incoherent|same_path_set|by_path|one_photo|fn typed|fn native|stored_key|take_native|ScanResult<|disagrees_with_preview|from_listed_row\("(?:dir|src)|from_native\(&link\)/,
            'C10-preview-keys-typed', 'the preview store keys a preview typed, as the start held its sources; a native engine reads its `std::path` sources back through `seam_path`'],
        # Wave 3b, the leaf check's two path spaces.
        [qr/LeafPath|validate_transfer_leaves|validate_leaves_for_route|per_source_names|refuse_per_source_leaves_here|validate_path_length|LandingClash|landing_clash|LeafIdentity|typed_sources,|dest_app,/,
            'C9-leaf-spaces', 'the leaf check runs in the space its route walks: the native engines\' `Path`, or a typed route\'s `AppPath` (`leaf_validation::LeafPath`)'],
        # Wave 3b, the start key.
        [qr/start_key|engine_twin|let _sources: Vec<PathBuf>/,
            'C8-start-key-typed', 'a start keys its sources by their canonical twin, typed (`wire_paths::start_key`), ❌ never the bridge round trip'],
        # Wave 3a, the scan seam and the transfer tree's two path spaces.
        [qr/legacy_unchecked\(&std::path::PathBuf::from|app_path_of_native\(&root\.join/,
            'T8-volume-rooted', 'a cell that handed the engine a relative bridge source names it volume-rooted, typed (the WAIT (f) flip, decided)'],
        [qr/TreePath|TreeSources|LandingFolders|native_source|under_native|node_at_failure|from_sources::|TreeModel::shown|model\.shown|names_below|installed_native/,
            'C7-tree-spaces', 'the transfer tree keys each engine in its own path space (`transfer_tree/keys.rs`)'],
        [qr/ScanRecorder|ScanOutages|ScanRecording|Recorded::|recorder\.|boundary\.(?:file|dir|subtree|through_outages)|for_boundary|std_path_for_host|EntryNames|spell_below|app_spelling_below|note_path|note_native|TreeRecorder|from_per_path|scan_subtree_with_oracle|run_oracle_aware_batch_scan|run_volume_scan_preview|lost_connection|map_failure_after_wait/,
            'C6-scan-seam-typed', 'the scan seam (recorder, boundary, outage judge) takes the walk app paths as they are'],
        [qr/patch_display_path|patch_(?:mutation|created|modified|deleted|renamed)_at|display_path_for/,
            'C1-seam-typed', 'the `std::path` twin of a typed seam goes; the typed form keeps the base name'],
        [qr/scan_(?:tree|one|trees|conflicts)_at|fold_batch_at|\bbridged\(/,
            'C1-seam-typed', 'the `std::path` twin of a typed seam goes; the typed form keeps the base name'],
        [qr/\b(?:overlay_row|write_into|sync_into|commit_rows_with_counts|on_volume|host_app_path|app_path_of|host_path_of|portal_row|materialize_markdown_image|VolumeImage)\b/,
            'C1-seam-typed', 'the `std::path` twin of a typed seam goes; the typed form keeps the base name'],
        [qr/MountRoot|from_native_row|rerooted|root_app|app_root_for|dot_git/,
            'C2-remote-root', 'a root the OS or a minted prefix spelled is held at the native-row or listed-row door'],
        [qr/BridgedPath|app_root\(\)|app_root_path/,
            'C2-remote-root', '`RemoteRoot` holds its root as a listed app path plus the `std::path` text its std callers anchor'],
        [qr/root_echo/, 'C3-typed-arithmetic', 'the root echo reads its two spellings by app-path arithmetic, POSIX on every host'],
        [qr/volume_path_leads_to|create_directory\(dir\)|ancestor/,
            'C3-typed-arithmetic', '`create_directory_all` walks its ancestors by `parent()`, errors carry `wire()`'],
        [qr/canonicali[sz]e|app_verbatim|app_of|os_text|resolve_(?:links|spelled)/,
            'C4-fixture-door', 'the in-memory fixture reads a `std::path` argument at `from_native_row` and a link target as its text'],
        [qr/lane_key|LaneKey|SourceChanged/, 'C5-text-exit', 'text that left through `as_std_legacy` + lossy now leaves through `wire()`'],
        [qr/from_listed_row/, 'T6-listed-row', 'a cell pinning a non-canonical or relative spelling builds it at the listed-row door'],
        [qr/allowed-native-text/, 'T7-pin-directive', 'a `std::path` helper pin takes the per-site directive'],
    );
    for my $rule (@rules) {
        my ($re, $class, $note) = @$rule;
        return ($class, $note) if $before =~ $re || $after =~ $re;
    }
    return ('T1-typed-literal', 'a cell names its path typed: `app_path!`, `app_path_of_wire`, or the volume root') if $after =~ /app_path!|app_path_of_wire|\.root\(\)/;
    return ('F-fallout', 'an import, a doc line, or a type the rows above changed');
};
1;
