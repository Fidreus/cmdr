use crate::model::{
    ChildState, CompareOptions, DEFAULT_TOLERANCE_SECS, NodeId, NodeKind, PlanAction, SyncItem, SyncNode, SyncPairs,
    SyncTreeBuilder, TreeBuildError, Verdict,
};

fn file(name: &str, size: u64) -> SyncNode {
    SyncNode {
        name: name.to_string(),
        kind: NodeKind::File,
        size: Some(size),
        mtime: Some(1_700_000_000),
    }
}

fn dir(name: &str) -> SyncNode {
    SyncNode {
        name: name.to_string(),
        kind: NodeKind::Dir,
        size: None,
        mtime: None,
    }
}

#[test]
fn a_folders_children_are_one_contiguous_run_wherever_its_listing_lands() {
    let mut builder = SyncTreeBuilder::new();
    let root = builder.tree().root();
    let top: Vec<NodeId> = builder
        .add_children(root, [dir("docs"), file("a.txt", 1), dir("photos")])
        .unwrap()
        .collect();
    // `photos` lands before `docs`, as concurrent listings may.
    let photos: Vec<NodeId> = builder.add_children(top[2], [file("p1.jpg", 10)]).unwrap().collect();
    let docs: Vec<NodeId> = builder
        .add_children(top[0], [file("d1.md", 2), file("d2.md", 3)])
        .unwrap()
        .collect();
    let tree = builder.build();

    assert_eq!(tree.node_count(), 7);
    assert_eq!(tree.node(root).name, "");
    assert_eq!(tree.children(root).collect::<Vec<_>>(), top);
    assert_eq!(tree.children(top[0]).collect::<Vec<_>>(), docs);
    assert_eq!(tree.children(top[2]).collect::<Vec<_>>(), photos);
    assert_eq!(tree.children(top[0]).len(), 2);
    let names: Vec<&str> = tree.children(top[0]).map(|id| tree.node(id).name.as_str()).collect();
    assert_eq!(names, ["d1.md", "d2.md"]);
    assert_eq!(tree.parent(docs[1]), Some(top[0]));
    assert_eq!(tree.parent(root), None);
    assert_eq!(tree.child_state(top[0]), ChildState::Read);
    assert_eq!(tree.child_state(top[1]), ChildState::NotRead);
    assert_eq!(tree.children(top[1]).len(), 0);
}

#[test]
fn a_folder_is_listed_once_and_only_folders_have_children() {
    let mut builder = SyncTreeBuilder::new();
    let root = builder.tree().root();
    let ids: Vec<NodeId> = builder
        .add_children(root, [file("a.txt", 1), dir("locked"), dir("empty")])
        .unwrap()
        .collect();

    assert_eq!(
        builder.add_children(root, [file("b", 1)]),
        Err(TreeBuildError::AlreadyListed)
    );
    assert_eq!(
        builder.add_children(ids[0], [file("b", 1)]),
        Err(TreeBuildError::NotAFolder)
    );
    assert_eq!(builder.mark_unreadable(ids[1]), Ok(()));
    assert_eq!(
        builder.add_children(ids[1], [file("b", 1)]),
        Err(TreeBuildError::AlreadyListed)
    );
    assert_eq!(builder.add_children(ids[2], []).map(|r| r.len()), Ok(0));

    let tree = builder.build();
    assert_eq!(tree.node_count(), 4);
    // Unreadable and read-but-empty are different answers: only the second is "no children".
    assert_eq!(tree.child_state(ids[1]), ChildState::Unreadable);
    assert_eq!(tree.child_state(ids[2]), ChildState::Read);
}

#[test]
fn optional_ids_cost_no_extra_space() {
    assert_eq!(size_of::<Option<NodeId>>(), 4);
    assert_eq!(size_of::<SyncItem>(), 16);
    // `DETAILS.md` § "Memory layout" counts on these.
    assert_eq!(size_of::<SyncNode>(), 64);
    let mut pairs = SyncPairs::new();
    let item = SyncItem {
        parent: None,
        left: Some(NodeId::ROOT),
        right: None,
        verdict: Verdict::LeftOnly,
        time_order: None,
        default_action: PlanAction::CopyToRight,
        action: PlanAction::CopyToRight,
    };
    let id = pairs.push(item).unwrap();
    assert_eq!(id.index(), 0);
    assert_eq!(*pairs.get(id), item);
    assert_eq!(pairs.iter().count(), 1);
}

/// The frontend, `sync-profiles.json`, and `bindings.ts` read these exact words,
/// so a rename here is a wire break.
#[test]
fn the_wire_words_are_the_frontends() {
    assert_eq!(serde_json::to_value(Verdict::ContentPending).unwrap(), "contentPending");
    assert_eq!(serde_json::to_value(PlanAction::CopyToRight).unwrap(), "copyToRight");
    assert_eq!(
        serde_json::to_value(CompareOptions::default()).unwrap(),
        serde_json::json!({
            "by": "dateAndSize",
            "toleranceSecs": 2,
            "ignoreHourShift": false,
            "timeOffsetSecs": 0,
            "subfolders": true,
            "includeHidden": false,
            "filter": { "include": [], "exclude": [] },
        })
    );
    // A profile saved before a field existed still loads, with that field's default.
    let older: CompareOptions = serde_json::from_str(r#"{"by":"sizeOnly"}"#).unwrap();
    assert_eq!(older.tolerance_secs, DEFAULT_TOLERANCE_SECS);
    assert!(older.subfolders);
}
