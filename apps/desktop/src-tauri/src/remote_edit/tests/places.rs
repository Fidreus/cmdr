//! Which words a file gets: read off its volume's id and path, so a phone that's unplugged is one still.

use cmdr_fs::app_path::app_text::read_on_volume;
use cmdr_fs::testing::test_volume_id;

use super::super::snapshot::place;
use super::super::wire::RemoteEditPlace;

#[test]
fn a_file_is_on_a_server_on_a_device_or_in_a_zip() {
    use RemoteEditPlace::{Device, Server, Zip};
    for (volume, path, wanted) in [
        (
            "sftp-12345678",
            "sftp://test_user_1@testnas.local:22/etc/site.conf",
            Server,
        ),
        ("smb-12345678", "smb-in-app://testnas.local/docs/site.conf", Server),
        (
            "s3-12345678",
            "s3://12345678@testnas.local:443/bucket/site.conf",
            Server,
        ),
        ("mtp-12345678:65537", "/DCIM/notes.txt", Device),
        ("adb-12345678", "/sdcard/notes.txt", Device),
        ("mtp-12345678:65537", "/DCIM/site.zip/index.html", Zip),
        ("root", "/docs/site.zip/index.html", Zip),
    ] {
        let path = read_on_volume(path).expect("a path");
        assert_eq!(place(&test_volume_id(volume), &path), wanted, "{volume}");
    }
}
