//! The fake's ACLs and tags: what a write says of them, and what the server answers when asked. The
//! account behind the fake is [`OWNER`].

use std::collections::VecDeque;

use cmdr_fs::ignore_poison::IgnorePoison as _;

use super::wire::{NOT_FOUND, error, header, ok_xml};
use super::{FakeS3, World};

pub(in crate::volume) const OWNER: &str = "owner1";

/// What a write said about who may read its object, and its tags.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub(in crate::volume) struct Said {
    /// Each `x-amz-acl` and `x-amz-grant-*` line, by name.
    pub acl: Vec<(String, String)>,
    pub tags: Option<String>,
}

impl Said {
    pub(super) fn by(head: &str) -> Self {
        let names = [
            "x-amz-acl",
            "x-amz-grant-full-control",
            "x-amz-grant-read",
            "x-amz-grant-read-acp",
            "x-amz-grant-write-acp",
        ];
        let said = |name: &str| Some((name.to_owned(), header(head, name)?.to_owned()));
        Self {
            acl: names.into_iter().filter_map(said).collect(),
            tags: header(head, "x-amz-tagging").map(str::to_owned),
        }
    }

    pub(super) fn tag_count(&self, access: &Access) -> String {
        match &self.tags {
            Some(tags) if !access.hides_tag_count => {
                format!("x-amz-tagging-count: {}\r\n", tags.split('&').count())
            }
            _ => String::new(),
        }
    }
}

/// `(status, code)` of a refusal.
pub(in crate::volume) type Refusal = (&'static str, &'static str);

pub(in crate::volume) const DENIED: Refusal = ("403 Forbidden", "AccessDenied");
pub(in crate::volume) const BUSY: Refusal = ("503 Service Unavailable", "SlowDown");
const UNKNOWN: Refusal = ("501 Not Implemented", "NotImplemented");

#[derive(Default)]
pub(super) struct Access {
    /// Whether the server has ACLs at all.
    has_acls: bool,
    has_tags: bool,
    /// What the next questions about an ACL are answered with, one each; then the truth.
    acl_refusals: VecDeque<Refusal>,
    /// What every question about tags is answered with.
    tag_refusal: Option<Refusal>,
    hides_tag_count: bool,
    /// Takes ACL headers with a 200 and does nothing with them.
    ignores_acl_headers: bool,
    /// Refuses a write that names an ACL, as AWS does for a key without `s3:PutObjectAcl`.
    refuses_acl_headers: bool,
    /// Every question about an ACL so far.
    acl_asks: usize,
}

impl FakeS3 {
    /// Gives the object at `key` the ACL these write headers name. From here on the fake has ACLs.
    pub(in crate::volume) fn give_acl(&self, key: &str, headers: &[(&str, &str)]) {
        let mut world = self.world.lock_ignore_poison();
        world.access.has_acls = true;
        let object = world.objects.get_mut(key).expect("an object to give it to");
        object.said.acl = headers
            .iter()
            .map(|(name, value)| ((*name).into(), (*value).into()))
            .collect();
    }

    /// Gives the object at `key` tags. From here on the fake has them.
    pub(in crate::volume) fn give_tags(&self, key: &str, tags: &str) {
        let mut world = self.world.lock_ignore_poison();
        world.access.has_tags = true;
        world.objects.get_mut(key).expect("an object to tag").said.tags = Some(tags.into());
    }

    /// Answers the next questions about an ACL with these, one each.
    pub(in crate::volume) fn refuse_acl_asks(&self, with: &[Refusal]) {
        self.world.lock_ignore_poison().access.acl_refusals = with.iter().copied().collect();
    }

    /// Answers every question about tags with this. A HEAD still counts them, unless `quietly`, as
    /// AWS does for a key that may not read them.
    pub(in crate::volume) fn refuse_tag_asks(&self, with: Refusal, quietly: bool) {
        let mut world = self.world.lock_ignore_poison();
        world.access.has_tags = true;
        world.access.tag_refusal = Some(with);
        world.access.hides_tag_count = quietly;
    }

    pub(in crate::volume) fn ignore_acl_headers(&self) {
        self.world.lock_ignore_poison().access.ignores_acl_headers = true;
    }

    pub(in crate::volume) fn refuse_acl_headers(&self) {
        self.world.lock_ignore_poison().access.refuses_acl_headers = true;
    }

    pub(in crate::volume) fn acl_asks(&self) -> usize {
        self.world.lock_ignore_poison().access.acl_asks
    }
}

/// The refusal of a write that names an ACL it may not, before anything is stored.
pub(super) fn refused_write(world: &World, head: &str) -> Option<String> {
    let refused = world.access.refuses_acl_headers && !Said::by(head).acl.is_empty();
    refused.then(|| error(DENIED.0, DENIED.1))
}

pub(super) fn acl_answer(world: &mut World, key: &str) -> String {
    let access = &mut world.access;
    access.acl_asks += 1;
    if let Some((status, code)) = access.acl_refusals.pop_front() {
        return error(status, code);
    }
    if !access.has_acls {
        return error(UNKNOWN.0, UNKNOWN.1);
    }
    let Some(object) = world.objects.get(key) else {
        return NOT_FOUND.into();
    };
    // Written by this fake's own account, with its headers thrown away.
    let is_ignored = world.access.ignores_acl_headers && object.etag != "\"original\"";
    let grants: String = match is_ignored {
        true => canned("private"),
        false if object.said.acl.is_empty() => canned("private"),
        false => object
            .said
            .acl
            .iter()
            .map(|(name, value)| grants_of(name, value))
            .collect(),
    };
    ok_xml(&format!(
        "<AccessControlPolicy xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Owner><ID>{OWNER}</ID></Owner>\
         <AccessControlList>{grants}</AccessControlList></AccessControlPolicy>"
    ))
}

pub(super) fn tags_answer(world: &mut World, key: &str) -> String {
    if let Some((status, code)) = world.access.tag_refusal {
        return error(status, code);
    }
    if !world.access.has_tags {
        return error(UNKNOWN.0, UNKNOWN.1);
    }
    let tags = world.objects.get(key).and_then(|object| object.said.tags.clone());
    let set: String = tags
        .iter()
        .flat_map(|tags| tags.split('&'))
        .filter_map(|pair| pair.split_once('='))
        .map(|(key, value)| format!("<Tag><Key>{key}</Key><Value>{value}</Value></Tag>"))
        .collect();
    ok_xml(&format!("<Tagging><TagSet>{set}</TagSet></Tagging>"))
}

fn grants_of(header: &str, value: &str) -> String {
    let permission = match header {
        "x-amz-acl" => return canned(value),
        "x-amz-grant-full-control" => "FULL_CONTROL",
        "x-amz-grant-read" => "READ",
        "x-amz-grant-read-acp" => "READ_ACP",
        _ => "WRITE_ACP",
    };
    let grantee = |whom: &str| match whom.trim().split_once('=') {
        Some(("id", id)) => grant("CanonicalUser", "ID", id.trim_matches('"'), permission),
        Some((_, uri)) => grant("Group", "URI", uri.trim_matches('"'), permission),
        None => String::new(),
    };
    value.split(',').map(grantee).collect()
}

fn canned(name: &str) -> String {
    let all = |group: &str, permission: &str| {
        let uri = format!("http://acs.amazonaws.com/groups/global/{group}");
        grant("Group", "URI", &uri, permission)
    };
    let owners = grant("CanonicalUser", "ID", OWNER, "FULL_CONTROL");
    owners
        + &match name {
            "public-read" => all("AllUsers", "READ"),
            "public-read-write" => all("AllUsers", "READ") + &all("AllUsers", "WRITE"),
            "authenticated-read" => all("AuthenticatedUsers", "READ"),
            _ => String::new(),
        }
}

fn grant(kind: &str, by: &str, whom: &str, permission: &str) -> String {
    format!(
        "<Grant><Grantee xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:type=\"{kind}\">\
         <{by}>{whom}</{by}></Grantee><Permission>{permission}</Permission></Grant>"
    )
}
