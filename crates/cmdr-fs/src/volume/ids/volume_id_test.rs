use crate::volume::{network_volume_id, root_volume_id};
use std::collections::HashMap;
use std::hash::Hash;

use super::super::*;
use super::{VolumeId, stored_volume_id};

/// Fails to COMPILE when `$ty` implements `$bound`: with the bound met, two impls of
/// `Ambiguous` apply and the `_` can't be inferred.
macro_rules! assert_not_impl {
    ($ty:ty: $($bound:tt)+) => {
        const _: fn() = || {
            trait Ambiguous<A> {
                fn answer() {}
            }
            impl<T: ?Sized> Ambiguous<()> for T {}
            #[allow(dead_code, reason = "only names the second impl")]
            struct Met;
            impl<T: ?Sized + $($bound)+> Ambiguous<Met> for T {}
            let _ = <$ty as Ambiguous<_>>::answer;
        };
    };
}

// The doors that must stay shut. Each would let text become an id, or an id pass as any
// other text, without a name a reviewer can search for.
assert_not_impl!(VolumeId: From<String>);
assert_not_impl!(VolumeId: From<&'static str>);
assert_not_impl!(VolumeId: std::str::FromStr);
assert_not_impl!(VolumeId: Default);
assert_not_impl!(VolumeId: serde::de::DeserializeOwned);
assert_not_impl!(VolumeId: std::ops::Deref);
assert_not_impl!(VolumeId: AsRef<str>);
assert_not_impl!(VolumeId: AsRef<std::path::Path>);
assert_not_impl!(String: From<VolumeId>);

/// The ids minted outside the derived schemes. Tabs, favorites, and last-used paths name
/// them in saved state, so their text can't move.
#[test]
fn the_fixed_ids_keep_the_text_saved_state_names() {
    assert_eq!(root_volume_id().as_str(), "root");
    assert_eq!(root_volume_id().as_str(), DEFAULT_VOLUME_ID);
    assert_eq!(network_volume_id().as_str(), "network");
    assert_eq!(network_volume_id().as_str(), NETWORK_VOLUME_ID);
    assert_eq!(favorite_volume_id("f1").as_str(), "fav-f1");
    assert_eq!(cloud_provider_volume_id("icloud").as_str(), "cloud-icloud");
    // A provider Cmdr doesn't know is named by its folder, whatever its case.
    assert_eq!(cloud_provider_volume_id("Tresorit").as_str(), "cloud-tresorit");
}

#[test]
fn a_routed_id_names_its_route_and_its_identity() {
    let routes = [
        (VolumeRoute::Archive, "archive-"),
        (VolumeRoute::ArchiveInSnapshot, "archive-in-snapshot-"),
        (VolumeRoute::NestedArchive, "nested-archive-"),
        (VolumeRoute::GitPortal, "git-portal-"),
        (VolumeRoute::ResticView, "restic-"),
    ];
    let mut seen = std::collections::HashSet::new();
    for (route, prefix) in routes {
        let id = routed_volume_id(route, &"/a");
        let hash = id.as_str().strip_prefix(prefix).expect("the route's prefix");
        assert_eq!(hash.len(), 16, "{id}");
        assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
        assert_eq!(id, routed_volume_id(route, &"/a"), "one place, one id");
        assert_ne!(id, routed_volume_id(route, &"/b"), "two places, two ids");
        assert!(seen.insert(id), "two routes over one place are two volumes");
    }
}

/// A repo path on two volumes is two repos, and the split between the two parts counts.
#[test]
fn every_part_of_a_routed_identity_tells_volumes_apart() {
    let view = |volume: &str, repo: &str| routed_volume_id(VolumeRoute::ResticView, &(volume, repo));
    assert_ne!(view("root", "/repo"), view("path-usb", "/repo"));
    assert_ne!(view("ab", "c"), view("a", "bc"));
}

#[test]
fn a_self_extracting_archive_is_told_apart_by_where_its_archive_starts() {
    let archive = routed_volume_id(VolumeRoute::Archive, &"/setup.exe");
    let at = |offset| routed_volume_id(VolumeRoute::SelfExtractingArchive { offset }, &"/setup.exe");
    assert_eq!(at(512).as_str(), format!("{archive}-sfx512"));
    assert_ne!(at(512), at(1024));
}

#[test]
fn an_id_crosses_the_wire_and_the_store_as_the_same_plain_string() {
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Row {
        #[serde(with = "stored_volume_id")]
        volume: VolumeId,
    }

    let id = smb_volume_id("testnas.local", 445, "public");
    let text = id.as_str().to_owned();
    assert_eq!(serde_json::to_string(&id).unwrap(), format!("\"{text}\""));
    assert_eq!(id.to_string(), text);

    let row = Row { volume: id.clone() };
    let json = serde_json::to_string(&row).unwrap();
    assert_eq!(json, format!("{{\"volume\":\"{text}\"}}"));
    assert_eq!(serde_json::from_str::<Row>(&json).unwrap(), row);
    assert!(serde_json::from_str::<Row>("{\"volume\":7}").is_err());

    assert_eq!(VolumeId::from_wire(text), id, "a minted id comes back as itself");
}

/// A codec takes away serde's own "absent means `None`", so a row an older version wrote
/// without the field has to be pinned.
#[test]
fn an_optional_id_and_a_list_read_as_their_plain_text_forms_do() {
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Row {
        #[serde(default, with = "stored_volume_id::option")]
        volume: Option<VolumeId>,
        #[serde(with = "stored_volume_id::list")]
        seen: Vec<VolumeId>,
    }
    let read = |json: &str| serde_json::from_str::<Row>(json).unwrap();

    let id = smb_volume_id("testnas.local", 445, "public");
    let row = Row {
        volume: Some(id.clone()),
        seen: vec![id.clone()],
    };
    let json = serde_json::to_string(&row).unwrap();
    assert_eq!(json, format!("{{\"volume\":\"{id}\",\"seen\":[\"{id}\"]}}"));
    assert_eq!(read(&json), row);

    let none = Row {
        volume: None,
        seen: vec![],
    };
    assert_eq!(serde_json::to_string(&none).unwrap(), "{\"volume\":null,\"seen\":[]}");
    assert_eq!(read("{\"volume\":null,\"seen\":[]}"), none);
    assert_eq!(read("{\"seen\":[]}"), none, "an absent id is no id");
}

/// `bindings.ts` names every volume id `string`, never a type of its own.
#[test]
fn the_bindings_call_it_a_string() {
    let mut types = specta::Types::default();
    let id = <VolumeId as specta::Type>::definition(&mut types);
    let string = <String as specta::Type>::definition(&mut types);
    assert_eq!(format!("{id:?}"), format!("{string:?}"));
}

/// The registry is keyed by `VolumeId` and asked by the `&str` a caller still holds, which
/// is only sound while an id hashes and compares as its text does.
#[test]
fn a_map_keyed_by_id_answers_a_lookup_by_text() {
    fn hash(value: impl Hash) -> u64 {
        use std::hash::{DefaultHasher, Hasher};
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    let id = path_volume_id("/Volumes/My Disk");
    assert_eq!(hash(&id), hash(id.as_str()));
    let map = HashMap::from([(id.clone(), 1)]);
    assert_eq!(map.get(id.as_str()), Some(&1));
    assert_eq!(map.get("volumesmydisk"), None);
}

/// Two app stores key a map by volume id, and each file is older than the type.
#[test]
fn a_map_keyed_by_id_reads_and_writes_as_a_plain_json_object() {
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Store {
        #[serde(with = "stored_volume_id::map")]
        letters: std::collections::BTreeMap<VolumeId, String>,
    }

    let id = smb_volume_id("testnas.local", 445, "public");
    let stored = format!("{{\"letters\":{{\"{id}\":\"N\"}}}}");
    let store = serde_json::from_str::<Store>(&stored).unwrap();
    assert_eq!(store.letters.get(&id).map(String::as_str), Some("N"));
    assert_eq!(serde_json::to_string(&store).unwrap(), stored);
}
