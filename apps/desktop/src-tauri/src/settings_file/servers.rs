//! Saved servers in a settings file: what goes out of each store, and what comes back in.
//!
//! ❗ Each store entry is taken apart by name, with no `..`, so a field added to one doesn't compile
//! here until someone decides whether it may leave.

use cmdr_network::known_shares::{AuthOptions, ConnectionMode, KnownNetworkShare};
use cmdr_network::manual_servers::{self, ManualServerEntry};
use cmdr_network::nfs_known_places::{self, KnownNfsPlace};
use cmdr_network::s3_known_places;
use cmdr_network::server_guid::GuidProof;
use cmdr_network::sftp_known_servers::KnownSftpServer;
use cmdr_network::webdav_known_servers::KnownWebdavServer;
use cmdr_saved_servers::server_fields;
use cmdr_saved_servers::{KnownS3Place, S3ProviderChoice};
use serde_json::{Value, json};

use super::address;
use super::skipped::{Fields, Skipped, shown};
use super::wire::SettingsSkipReason;

/// An SMB server typed by address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmbHost {
    pub address: String,
    pub port: u16,
    pub name: String,
    pub username: Option<String>,
}

impl SmbHost {
    /// The address the way a person types it, which is what the add reads.
    pub fn typed(&self) -> String {
        let host = if self.address.contains(':') {
            format!("[{}]", self.address)
        } else {
            self.address.clone()
        };
        format!("smb://{host}:{}", self.port)
    }

    /// The id the store files it under.
    pub fn id(&self) -> String {
        manual_servers::generate_server_id(&self.address, self.port)
    }
}

/// An SMB share, and whether Cmdr may open its own fast connection to it.
#[derive(Debug, Clone)]
pub struct SmbShare {
    pub row: KnownNetworkShare,
    pub direct_connection: bool,
}

/// An S3 or NFS place, and the name of the account or server it belongs to.
#[derive(Debug, Clone)]
pub struct Named<P> {
    pub place: P,
    pub name: String,
}

/// Every saved server of a file.
#[derive(Debug, Clone, Default)]
pub struct Servers {
    pub sftp: Vec<KnownSftpServer>,
    pub webdav: Vec<KnownWebdavServer>,
    pub s3: Vec<Named<KnownS3Place>>,
    pub nfs: Vec<Named<KnownNfsPlace>>,
    pub smb_hosts: Vec<SmbHost>,
    pub smb_shares: Vec<SmbShare>,
    /// The [`sftp_label`]s of the servers whose entry named a private key file. Its path is shown to
    /// nobody and set nowhere.
    pub with_key_file: Vec<String>,
}

// ---------------------------------------------------------------------------
// Out
// ---------------------------------------------------------------------------

pub fn sftp_out(server: &KnownSftpServer) -> Option<Value> {
    let KnownSftpServer {
        host,
        port,
        username,
        display_name,
        remote_root,
        start_folder,
        key_file,
        use_agent,
        auto_reconnect,
        pinned,
        last_connected_at: _,
    } = server;
    Some(json!({
        "name": address::name(display_name),
        "host": address::host(host)?,
        "port": port,
        "username": address::account(username),
        "folder": remote_root,
        "startFolder": start_folder,
        "keyFile": key_file,
        "useAgent": use_agent,
        "autoReconnect": auto_reconnect,
        "pinned": pinned,
    }))
}

pub fn webdav_out(server: &KnownWebdavServer) -> Option<Value> {
    let KnownWebdavServer {
        url,
        username,
        display_name,
        remote_root,
        start_folder,
        auto_reconnect,
        pinned,
        last_connected_at: _,
    } = server;
    Some(json!({
        "name": address::name(display_name),
        "url": address::web_address(url)?,
        "username": address::account(username),
        "folder": remote_root,
        "startFolder": start_folder,
        "autoReconnect": auto_reconnect,
        "pinned": pinned,
    }))
}

pub fn s3_out(place: &KnownS3Place) -> Option<Value> {
    let KnownS3Place {
        provider,
        access_key_id,
        bucket,
        auto_reconnect,
        pinned,
        last_connected_at: _,
    } = place;
    Some(json!({
        "name": address::name(&s3_known_places::account_name(place)),
        "provider": without_secrets(provider.clone())?,
        "accessKeyId": access_key_id,
        "bucket": bucket,
        "autoReconnect": auto_reconnect,
        "pinned": pinned,
    }))
}

pub fn nfs_out(place: &KnownNfsPlace) -> Option<Value> {
    let KnownNfsPlace {
        host,
        port,
        export,
        uid,
        gid,
        other_gids,
        start_folder,
        auto_reconnect,
        pinned,
        last_connected_at: _,
    } = place;
    Some(json!({
        "name": address::name(&nfs_known_places::server_name(place)),
        "host": address::host(host)?,
        "port": port,
        "export": export,
        "uid": uid,
        "gid": gid,
        "otherGids": other_gids,
        "startFolder": start_folder,
        "autoReconnect": auto_reconnect,
        "pinned": pinned,
    }))
}

/// `None` for a server Cmdr noted by itself because something else had it mounted.
pub fn smb_host_out(host: &ManualServerEntry) -> Option<Value> {
    let ManualServerEntry {
        id: _,
        display_name,
        address,
        port,
        added_at: _,
        username,
        awaiting_first_connect: _,
        saved_from_mount,
    } = host;
    if *saved_from_mount {
        return None;
    }
    Some(json!({
        "name": address::name(display_name),
        "address": address::host(address)?,
        "port": port,
        "username": username.as_deref().map(address::account),
    }))
}

/// ❗ The address a mount dialed stays out: an import wouldn't take one ([`smb_share_in`]).
pub fn smb_share_out(share: &KnownNetworkShare, direct_connection: bool) -> Option<Value> {
    let KnownNetworkShare {
        server_name,
        share_name,
        protocol: _,
        last_connected_at: _,
        last_connection_mode: _,
        last_known_auth_options: _,
        username,
        address: _,
        port,
        volume_id: _,
        mount_path: _,
        pinned,
        server_guid: _,
        server_guid_proof: _,
    } = share;
    Some(json!({
        "server": address::server_name(server_name)?,
        "port": port,
        "share": share_name,
        "username": username.as_deref().map(address::account),
        "directConnection": direct_connection,
        "pinned": pinned,
    }))
}

/// `provider` with its endpoint cleaned, or `None` for one that isn't a web address.
fn without_secrets(provider: S3ProviderChoice) -> Option<S3ProviderChoice> {
    Some(match provider {
        S3ProviderChoice::Other {
            endpoint,
            region,
            path_style,
        } => S3ProviderChoice::Other {
            endpoint: address::web_address(&endpoint)?,
            region,
            path_style,
        },
        preset => preset,
    })
}

// ---------------------------------------------------------------------------
// What the summary calls each. ❗ Always with the address: a name alone could pass for a server or a
// folder the person knows.
// ---------------------------------------------------------------------------

pub fn label(name: &str, address: &str) -> String {
    match name.trim() {
        "" => shown(address),
        name => format!("{} ({})", shown(name), shown(address)),
    }
}

pub fn sftp_label(server: &KnownSftpServer) -> String {
    let address = format!("sftp://{}@{}:{}", server.username, server.host, server.port);
    label(&server.display_name, &address)
}

pub fn webdav_label(server: &KnownWebdavServer) -> String {
    label(&server.display_name, &server.url)
}

pub fn s3_label(named: &Named<KnownS3Place>) -> String {
    let endpoint = match &named.place.provider {
        // As typed: a port or a bare `http` says something too.
        S3ProviderChoice::Other { endpoint, .. } => endpoint.trim_end_matches('/').to_string(),
        _ => (named.place.params()).map_or_else(|_| String::new(), |params| params.host().to_string()),
    };
    match &named.place.bucket {
        Some(bucket) => label(&named.name, &format!("{endpoint}/{bucket}")),
        None => label(&named.name, &endpoint),
    }
}

pub fn nfs_label(named: &Named<KnownNfsPlace>) -> String {
    label(
        &named.name,
        &format!("nfs://{}{}", named.place.host, named.place.export),
    )
}

pub fn smb_host_label(host: &SmbHost) -> String {
    label(&host.name, &host.typed())
}

pub fn smb_share_label(share: &SmbShare) -> String {
    let port = share.row.port.map_or_else(String::new, |port| format!(":{port}"));
    label(
        "",
        &format!("smb://{}{port}/{}", share.row.server_name, share.row.share_name),
    )
}

// ---------------------------------------------------------------------------
// In
// ---------------------------------------------------------------------------

impl Servers {
    /// The `servers` section of a file.
    pub fn read(value: Value, skipped: &mut Skipped) -> Self {
        let mut servers = Self::default();
        let mut sections = Vec::new();
        if let Some(mut fields) = Fields::of(value, "servers", skipped) {
            for section in ["sftp", "webdav", "s3", "nfs", "smbServers", "smbShares"] {
                sections.push((section, fields.list(section)));
            }
            fields.finish();
        }
        for (section, entries) in sections {
            let at = format!("servers.{section}");
            for entry in entries {
                let Some(mut fields) = Fields::of(entry, &at, skipped) else {
                    continue;
                };
                let read = match section {
                    "sftp" => servers.sftp_in(&mut fields),
                    "webdav" => webdav_in(&mut fields).map(|server| servers.webdav.push(server)),
                    "s3" => s3_in(&mut fields).map(|place| servers.s3.push(place)),
                    "nfs" => nfs_in(&mut fields).map(|place| servers.nfs.push(place)),
                    "smbServers" => smb_host_in(&mut fields).map(|host| servers.smb_hosts.push(host)),
                    _ => smb_share_in(&mut fields).map(|share| servers.smb_shares.push(share)),
                };
                fields.finish();
                if read.is_none() {
                    skipped.add(&at, SettingsSkipReason::Invalid);
                }
            }
        }
        servers
    }

    fn sftp_in(&mut self, fields: &mut Fields<'_>) -> Option<()> {
        let display_name = name_in(fields);
        let host = fields.text("host").and_then(|host| address::host(&host));
        let port = port_in(fields, 22);
        let username = fields.text("username").map(|name| address::account(&name));
        let remote_root = fields.text("folder").unwrap_or_else(|| "/".to_string());
        let start_folder = fields.text("startFolder");
        let key_file = fields.take("keyFile").is_some();
        let use_agent = fields.switch("useAgent", false);
        let auto_reconnect = fields.switch("autoReconnect", true);
        let pinned = fields.switch("pinned", false);
        let server = KnownSftpServer {
            host: host?,
            port: port?,
            username: username?,
            display_name,
            start_folder: server_fields::sftp_start_folder_under_root(&remote_root, start_folder.as_deref())
                .ok()
                .flatten(),
            remote_root,
            key_file: None,
            use_agent,
            auto_reconnect,
            pinned,
            last_connected_at: String::new(),
        };
        if key_file {
            self.with_key_file.push(sftp_label(&server));
        }
        self.sftp.push(server);
        Some(())
    }
}

fn webdav_in(fields: &mut Fields<'_>) -> Option<KnownWebdavServer> {
    let display_name = name_in(fields);
    let url = fields.text("url").and_then(|url| address::web_address(&url));
    let username = fields.text("username").map(|name| address::account(&name));
    let remote_root = fields.text("folder").unwrap_or_else(|| "/".to_string());
    let start_folder = fields.text("startFolder");
    let auto_reconnect = fields.switch("autoReconnect", true);
    let pinned = fields.switch("pinned", false);
    let server = KnownWebdavServer {
        url: cmdr_network::webdav_known_servers::normalize_url(&url?),
        username: username.unwrap_or_default(),
        display_name,
        start_folder: server_fields::start_folder_under_root(&remote_root, start_folder.as_deref())
            .ok()
            .flatten(),
        remote_root,
        auto_reconnect,
        pinned,
        last_connected_at: String::new(),
    };
    server.endpoint().is_some().then_some(server)
}

fn s3_in(fields: &mut Fields<'_>) -> Option<Named<KnownS3Place>> {
    let name = name_in(fields);
    let provider = fields.typed::<S3ProviderChoice>("provider");
    let access_key_id = fields.text("accessKeyId");
    let bucket = fields.text("bucket");
    let auto_reconnect = fields.switch("autoReconnect", true);
    let pinned = fields.switch("pinned", false);
    let place = KnownS3Place {
        provider: without_secrets(provider?)?,
        access_key_id: access_key_id?,
        bucket,
        auto_reconnect,
        pinned,
        last_connected_at: String::new(),
    };
    place.volume_id().is_some().then_some(Named { place, name })
}

fn nfs_in(fields: &mut Fields<'_>) -> Option<Named<KnownNfsPlace>> {
    let name = name_in(fields);
    let host = fields.text("host").and_then(|host| address::host(&host));
    let port = fields.number::<u16>("port").filter(|port| *port != 0);
    let export = fields.text("export").filter(|export| export.starts_with('/'));
    let uid = fields.number("uid");
    let gid = fields.number("gid");
    let other_gids = fields.typed::<Vec<u32>>("otherGids").unwrap_or_default();
    let start_folder = fields.text("startFolder");
    let auto_reconnect = fields.switch("autoReconnect", true);
    let pinned = fields.switch("pinned", false);
    Some(Named {
        place: KnownNfsPlace {
            host: host?,
            port,
            export: cmdr_fs::volume::canonical_nfs_export(&export?),
            uid: uid?,
            gid: gid?,
            other_gids,
            start_folder: server_fields::start_folder_under_root("/", start_folder.as_deref())
                .ok()
                .flatten(),
            auto_reconnect,
            pinned,
            last_connected_at: String::new(),
        },
        name,
    })
}

fn smb_host_in(fields: &mut Fields<'_>) -> Option<SmbHost> {
    let name = name_in(fields);
    let address = fields.text("address").and_then(|host| address::host(&host));
    let port = port_in(fields, 445);
    let username = fields.text("username").map(|name| address::account(&name));
    let host = SmbHost {
        address: address?,
        port: port?,
        name,
        username,
    };
    // Read the way the add will read it, so it can't be refused halfway through.
    let parsed = manual_servers::parse_server_address(&host.typed()).ok()?;
    (parsed.host == host.address && parsed.port == host.port && parsed.share_path.is_none()).then_some(host)
}

/// ❗ The server is the name the row files it under, which is also what a saved password is found by,
/// so a row never says "called this, reached there": with a separate address, a file could point the
/// name of a server the person knows at someone else's machine, and the next connect would sign in to
/// it. The dial goes by the name.
fn smb_share_in(fields: &mut Fields<'_>) -> Option<SmbShare> {
    let server_name = fields.text("server").and_then(|name| address::server_name(&name));
    let port = fields.number::<u16>("port").filter(|port| *port != 0);
    let share_name = fields
        .text("share")
        .filter(|share| !share.trim().is_empty() && !share.contains(['/', '\\']));
    let username = fields.text("username").map(|name| address::account(&name));
    let direct_connection = fields.switch("directConnection", true);
    let pinned = fields.switch("pinned", false);
    let (last_connection_mode, last_known_auth_options) = if username.is_some() {
        (ConnectionMode::Credentials, AuthOptions::CredentialsOnly)
    } else {
        (ConnectionMode::Guest, AuthOptions::GuestOrCredentials)
    };
    Some(SmbShare {
        row: KnownNetworkShare {
            server_name: server_name?,
            share_name: share_name?,
            protocol: "smb".to_string(),
            last_connected_at: String::new(),
            last_connection_mode,
            last_known_auth_options,
            username,
            address: None,
            port,
            volume_id: None,
            mount_path: None,
            pinned,
            server_guid: None,
            server_guid_proof: GuidProof::default(),
        },
        direct_connection,
    })
}

fn name_in(fields: &mut Fields<'_>) -> String {
    fields
        .text("name")
        .map(|name| address::name(name.trim()))
        .unwrap_or_default()
}

/// The port, `default` when there's none, `None` when it can't be one.
fn port_in(fields: &mut Fields<'_>, default: u16) -> Option<u16> {
    match fields.take("port") {
        None => Some(default),
        Some(value) => value
            .as_u64()
            .and_then(|port| u16::try_from(port).ok())
            .filter(|port| *port != 0),
    }
}
