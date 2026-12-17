//! "Change attributes" against the fixture's Samba (4.23.8, `alpine:3.24`): the shared
//! contract, the four DOS attributes on and off, a folder's, and the config they rest on.
//!
//! Every cell is `#[ignore]`d; start the containers with `apps/desktop/test/smb-servers/start.sh`,
//! then `cargo nextest run -p cmdr-smb --run-ignored only change_attributes`.

use super::test_support::*;
use cmdr_fs::metadata::{AttributeChange, AttributeState, BitChange, DosAttributes};
use cmdr_fs::volume::{Volume, conformance};

/// What Samba's `testparm` says `parameter` is on the guest fixture.
fn samba_parameter(parameter: &str) -> String {
    run_in_the_guest_container(&["testparm", "-s", "-v", &format!("--parameter-name={parameter}")])
        .trim()
        .to_string()
}

/// ❗ The round trips below are only as true as the config they ran on: with
/// `store dos attributes` off, Samba maps Archive, Hidden, and System onto the mode's `x`
/// bits (`map *`), which a chmod elsewhere would change under the attributes.
fn assert_dos_attributes_are_stored_as_written() {
    assert_eq!(samba_parameter("store dos attributes"), "Yes");
    assert_eq!(samba_parameter("map readonly"), "no");
    assert_eq!(samba_parameter("map hidden"), "No");
    assert_eq!(samba_parameter("map system"), "No");
}

#[tokio::test]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_change_attributes_keeps_the_shared_contract() {
    assert_dos_attributes_are_stored_as_written();
    let vol = make_docker_volume().await;
    let dir = test_dir_name();
    ensure_clean(&vol, &dir).await;
    let at = |name: &str| app_at(vol.root(), &format!("{dir}/{name}"));
    vol.create_directory(&app_at(vol.root(), &dir)).await.unwrap();
    vol.create_file(&at("a.txt"), b"a").await.unwrap();
    vol.create_file(&at("b.txt"), b"b").await.unwrap();
    vol.create_directory(&at("real")).await.unwrap();
    let on_disk = format!("/shares/public/{dir}");
    run_in_the_guest_container(&["ln", "-s", "real", &format!("{on_disk}/folder-link")]);
    run_in_the_guest_container(&["ln", "-s", "a.txt", &format!("{on_disk}/file-link")]);

    assert!(
        vol.read_attributes(&at("a.txt")).await.unwrap().identity.is_some(),
        "Samba names the node (`FileInternalInformation`), so the different-item cell checks something"
    );
    conformance::attributes::assert_attributes_round_trip(&vol, &at("a.txt")).await;
    conformance::attributes::assert_a_change_keeps_each_items_other_bits(&vol, &at("a.txt"), &at("b.txt")).await;
    conformance::attributes::assert_attributes_never_follow_a_link(&vol, &at("folder-link"), &at("real")).await;
    conformance::attributes::assert_attributes_never_follow_a_link(&vol, &at("file-link"), &at("a.txt")).await;
    conformance::attributes::assert_attributes_of_a_missing_path_are_not_found(&vol, &at("gone.txt"), &at("a.txt"))
        .await;
    conformance::attributes::assert_a_write_refuses_a_different_item(&vol, &at("a.txt")).await;

    ensure_clean(&vol, &dir).await;
}

/// All four on, then all four off: SET_INFO replaces the whole settable word, and an empty
/// one goes as `NORMAL` (0 would mean "don't change"), so clearing every attribute reads
/// back none.
#[tokio::test]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_change_attributes_sets_all_four_then_clears_them() {
    assert_dos_attributes_are_stored_as_written();
    let vol = make_docker_volume().await;
    let dir = test_dir_name();
    ensure_clean(&vol, &dir).await;
    vol.create_directory(&app_at(vol.root(), &dir)).await.unwrap();
    let file = app_at(vol.root(), &format!("{dir}/four.txt"));
    vol.create_file(&file, b"4").await.unwrap();

    for (to, expected) in [
        (BitChange::On, DosAttributes::ALL),
        (BitChange::Off, DosAttributes::NONE),
    ] {
        let current = vol.read_attributes(&file).await.unwrap();
        let target = AttributeChange::NONE.with_dos(DosAttributes::ALL, to).target(&current);
        let written = vol.write_attributes(&file, &target).await.unwrap();
        assert_eq!(written.dos, expected, "the write answers {expected:?}");
        assert_eq!(vol.read_attributes(&file).await.unwrap().dos, expected);
    }

    ensure_clean(&vol, &dir).await;
}

/// A folder takes Hidden, System, and Archive, and its Read-only box never moves: on a folder
/// that bit is Explorer's customization marker, so a change never offers or writes it.
#[tokio::test]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_change_attributes_on_a_folder_leaves_its_read_only_bit() {
    let vol = make_docker_volume().await;
    let dir = test_dir_name();
    ensure_clean(&vol, &dir).await;
    vol.create_directory(&app_at(vol.root(), &dir)).await.unwrap();
    let folder = app_at(vol.root(), &format!("{dir}/folder"));
    vol.create_directory(&folder).await.unwrap();

    let before = vol.read_attributes(&folder).await.unwrap();
    assert_eq!(before.kind, cmdr_fs::volume::EntryKind::Directory);
    let target = AttributeChange::NONE
        .with_dos(DosAttributes::ALL, BitChange::On)
        .target(&before);
    let written = vol.write_attributes(&folder, &target).await.unwrap();
    let three = DosAttributes::HIDDEN | DosAttributes::SYSTEM | DosAttributes::ARCHIVE;
    assert!(written.dos.contains(three), "{written:?}");
    assert_eq!(
        written.dos.contains(DosAttributes::READ_ONLY),
        before.dos.contains(DosAttributes::READ_ONLY)
    );
    let back = AttributeState {
        dos: before.dos,
        ..written
    };
    assert_eq!(vol.write_attributes(&folder, &back).await.unwrap().dos, before.dos);

    ensure_clean(&vol, &dir).await;
}

/// A dotfile stays Hidden whatever is written: Samba reports `HIDDEN` on every dotfile
/// (`hide dot files`, on by default). The write lands, and its answer says what resulted, so
/// the engine counts it not fully applied rather than claiming a change that didn't stick.
#[tokio::test]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_change_attributes_reports_a_dotfile_still_hidden() {
    assert_eq!(samba_parameter("hide dot files"), "Yes");
    let vol = make_docker_volume().await;
    let dir = test_dir_name();
    ensure_clean(&vol, &dir).await;
    vol.create_directory(&app_at(vol.root(), &dir)).await.unwrap();
    let dotfile = app_at(vol.root(), &format!("{dir}/.hidden-by-name"));
    vol.create_file(&dotfile, b".").await.unwrap();

    let current = vol.read_attributes(&dotfile).await.unwrap();
    assert!(current.dos.contains(DosAttributes::HIDDEN), "{current:?}");
    let target = AttributeChange::NONE
        .with_dos(DosAttributes::HIDDEN, BitChange::Off)
        .target(&current);
    let written = vol.write_attributes(&dotfile, &target).await.unwrap();
    assert!(
        written.dos.contains(DosAttributes::HIDDEN),
        "the name keeps it hidden: {written:?}"
    );
    assert!(
        !written.same_attributes(&target),
        "so the result differs from the target"
    );

    ensure_clean(&vol, &dir).await;
}
