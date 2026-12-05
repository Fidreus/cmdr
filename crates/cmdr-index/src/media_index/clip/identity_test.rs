use super::*;

/// The pinned image tower stamps the pinned model id and names its weights.
#[test]
fn the_pinned_image_tower_stamps_the_pinned_model() {
    let pinned = CLIP_TOWERS[0].weights_sha256;
    let s = stamp_for(pinned, "15.1.0");
    assert!(
        s.contains(&format!("model={CLIP_MODEL_ID}")),
        "the stamp names the model: {s}"
    );
    assert!(
        s.contains(&format!("img={}", &pinned[..12])),
        "the stamp names the weights: {s}"
    );
    assert!(s.contains("os=15.1.0"));
}

/// Regression: an older image tower's embeddings were stamped with the pinned model's id.
/// Any other image tower gets its own identity in the stamp, never the pinned id, so its
/// rows re-embed once the pinned model is swapped in.
#[test]
fn an_older_image_tower_stamps_its_own_identity() {
    let older = "0e6383d5a024391637e84ea8267288c41e3e09e1579b761e7630dda90e000219";
    let s = stamp_for(older, "15.1.0");
    assert!(!s.contains(CLIP_MODEL_ID), "never the pinned model's id: {s}");
    assert!(s.contains("model=unpinned"));
    assert!(s.contains("img=0e6383d5a024"));
    assert_ne!(s, stamp_for(CLIP_TOWERS[0].weights_sha256, "15.1.0"));
}

/// The stamp for what's on disk follows the image tower's own weights.
#[test]
fn the_installed_stamp_follows_the_image_tower_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path();
    let model_dir = clip_model_dir(data_dir);
    assert_eq!(installed_stamp(data_dir), None, "nothing installed, nothing stamped");

    for t in CLIP_TOWERS {
        std::fs::create_dir_all(compiled_path(&model_dir, t)).unwrap();
        write_marker(
            &model_dir,
            t,
            "0e6383d5a024391637e84ea8267288c41e3e09e1579b761e7630dda90e000219",
        )
        .unwrap();
    }
    let older = installed_stamp(data_dir).expect("installed");
    assert!(older.contains("model=unpinned"), "{older}");

    write_marker(&model_dir, &CLIP_TOWERS[0], CLIP_TOWERS[0].weights_sha256).unwrap();
    let pinned = installed_stamp(data_dir).expect("installed");
    assert!(pinned.contains(&format!("model={CLIP_MODEL_ID}")), "{pinned}");
    assert!(is_pinned(&model_dir, &CLIP_TOWERS[0]));
    assert!(
        !is_pinned(&model_dir, &CLIP_TOWERS[1]),
        "the text tower is still another model"
    );
}

/// The marker is the cache, so a tower is hashed once: with a marker, the weights file
/// isn't read at all.
#[test]
fn a_marked_tower_is_known_without_reading_its_weights() {
    let dir = tempfile::tempdir().unwrap();
    let model_dir = dir.path();
    let tower = &CLIP_TOWERS[0];
    std::fs::create_dir_all(compiled_path(model_dir, tower)).unwrap();
    assert_eq!(tower_identity(model_dir, tower), None, "no weights, no marker: unknown");
    write_marker(model_dir, tower, "abc").unwrap();
    assert_eq!(tower_identity(model_dir, tower).as_deref(), Some("abc"));
}
