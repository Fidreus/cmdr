//! Who may read an object, as its access control list (ACL) says, and how a write says the same.
//!
//! ❗ A write that names no ACL lands with the provider's default, whatever the object it replaces
//! had, so a save restates it ([`Acl::restated`]) or doesn't go at all.
//! `DETAILS.md` § "Who may read a saved object" has each provider's rules.

use std::collections::BTreeSet;

use crate::profile::ObjectAcls;

/// The canned ACL header, and the grants it stands in for.
const CANNED: &str = "x-amz-acl";
const EVERYONE: &str = "http://acs.amazonaws.com/groups/global/AllUsers";
const SIGNED_IN: &str = "http://acs.amazonaws.com/groups/global/AuthenticatedUsers";

/// Who a grant is for.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Grantee {
    /// One account, by its canonical ID. Empty where the server names nobody (MinIO's owner).
    Account(String),
    Everyone,
    /// Anyone with an account at the provider.
    SignedIn,
    /// Another of S3's predefined groups, by its URI.
    Group(String),
    /// GCS: a Google group by ID, a project's team included.
    GoogleGroup(String),
    /// Somebody no write header can name, as the server spells them.
    Other(String),
}

impl Grantee {
    pub(crate) fn group(uri: &str) -> Self {
        match uri {
            EVERYONE => Self::Everyone,
            SIGNED_IN => Self::SignedIn,
            other => Self::Group(other.to_owned()),
        }
    }
}

/// What a grant allows.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Permission {
    Read,
    Write,
    ReadAcl,
    WriteAcl,
    FullControl,
    Other(String),
}

impl Permission {
    pub(crate) fn of(text: &str) -> Self {
        match text {
            "READ" => Self::Read,
            "WRITE" => Self::Write,
            "READ_ACP" => Self::ReadAcl,
            "WRITE_ACP" => Self::WriteAcl,
            "FULL_CONTROL" => Self::FullControl,
            other => Self::Other(other.to_owned()),
        }
    }

    /// The header that grants it on an object. S3 has none for `WRITE`, which means nothing there.
    fn header(&self) -> Option<&'static str> {
        match self {
            Self::Read => Some("x-amz-grant-read"),
            Self::ReadAcl => Some("x-amz-grant-read-acp"),
            Self::WriteAcl => Some("x-amz-grant-write-acp"),
            Self::FullControl => Some("x-amz-grant-full-control"),
            Self::Write | Self::Other(_) => None,
        }
    }
}

pub(crate) type Grant = (Grantee, Permission);

/// An object's access control list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Acl {
    /// The owner's canonical ID.
    pub owner: String,
    pub grants: BTreeSet<Grant>,
}

/// How a write gives its object an [`Acl`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Restated {
    /// By naming none: it's what every new object gets.
    ByDefault,
    /// With these headers.
    With(Vec<(String, String)>),
    /// Not exactly, by any header this provider is known to take.
    CantBe,
}

impl Acl {
    /// The same access for the same people. ❗ Not the owner: a grant list says what each may do,
    /// and a write makes its own account the owner whatever it says.
    pub(crate) fn allows_the_same_as(&self, other: &Self) -> bool {
        self.grants == other.grants
    }

    /// How a write on a provider with these ACLs gives its object this one.
    pub(crate) fn restated(&self, acls: ObjectAcls) -> Restated {
        let owners = (Grantee::Account(self.owner.clone()), Permission::FullControl);
        if self.grants.contains(&owners) {
            let others: Vec<&Grant> = self.grants.iter().filter(|grant| **grant != owners).collect();
            // A GCS bucket has a default of its own, which may be public.
            if others.is_empty() && acls != ObjectAcls::Google {
                return Restated::ByDefault;
            }
            if let Some(canned) = canned(&others, acls) {
                return Restated::With(vec![(CANNED.to_owned(), canned.to_owned())]);
            }
        }
        match acls {
            ObjectAcls::CannedAndGrants => self.as_grant_headers().map_or(Restated::CantBe, Restated::With),
            ObjectAcls::NotTheirOwn | ObjectAcls::Canned | ObjectAcls::Google => Restated::CantBe,
        }
    }

    fn as_grant_headers(&self) -> Option<Vec<(String, String)>> {
        let mut headers: Vec<(String, String)> = Vec::new();
        for (grantee, permission) in &self.grants {
            let name = permission.header()?;
            let whom = match grantee {
                Grantee::Account(id) => named("id", id)?,
                Grantee::Everyone => named("uri", EVERYONE)?,
                Grantee::SignedIn => named("uri", SIGNED_IN)?,
                Grantee::Group(uri) => named("uri", uri)?,
                Grantee::GoogleGroup(_) | Grantee::Other(_) => return None,
            };
            match headers.iter_mut().find(|(held, _)| held == name) {
                Some((_, all)) => {
                    all.push_str(", ");
                    all.push_str(&whom);
                }
                None => headers.push((name.to_owned(), whom)),
            }
        }
        // No grant at all is an ACL no header can say.
        (!headers.is_empty()).then_some(headers)
    }
}

/// `id="…"`, for a value that can't break out of its quotes.
fn named(kind: &str, value: &str) -> Option<String> {
    let is_plain = !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b',' | b'\\'));
    is_plain.then(|| format!("{kind}=\"{value}\""))
}

/// The canned ACL that grants exactly `others` beside the owner's full control.
fn canned(others: &[&Grant], acls: ObjectAcls) -> Option<&'static str> {
    use Grantee::{Everyone, GoogleGroup, SignedIn};
    use Permission::{FullControl, Read, Write};
    let is_google = acls == ObjectAcls::Google;
    match others {
        [] => Some("private"),
        [(Everyone, Read)] => Some("public-read"),
        // GCS has it for buckets only.
        [(Everyone, Read), (Everyone, Write)] if !is_google => Some("public-read-write"),
        [(SignedIn, Read)] => Some("authenticated-read"),
        _ if is_google => {
            // The project's owners and editors with full control, its viewers reading: what a new
            // object gets unless the bucket says otherwise. ❗ The groups go by opaque IDs, so only
            // the ACL read back after the write proves it was them.
            let teams = |permission: &Permission| {
                let has = |grant: &&&Grant| matches!(grant.0, GoogleGroup(_)) && grant.1 == *permission;
                others.iter().filter(has).count()
            };
            (others.len() == 3 && teams(&FullControl) == 2 && teams(&Read) == 1).then_some("project-private")
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "acl_test.rs"]
mod acl_test;
