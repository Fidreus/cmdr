use super::*;
use crate::xml::parse_acl;

const NS: &str = "xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"";

/// S3's document: an owner `me`, and these `(grantee element, permission)`s.
fn s3(grants: &[(&str, &str)]) -> Acl {
    let grants: String = grants
        .iter()
        .map(|(grantee, permission)| format!("<Grant>{grantee}<Permission>{permission}</Permission></Grant>"))
        .collect();
    let body = format!(
        "<?xml version=\"1.0\"?><AccessControlPolicy xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">\
         <Owner><ID>me</ID><DisplayName/></Owner><AccessControlList>{grants}</AccessControlList></AccessControlPolicy>"
    );
    parse_acl(&body).expect("an ACL")
}

fn account(id: &str) -> String {
    format!("<Grantee {NS} xsi:type=\"CanonicalUser\"><ID>{id}</ID></Grantee>")
}

fn group(uri: &str) -> String {
    format!("<Grantee {NS} xsi:type=\"Group\"><URI>{uri}</URI></Grantee>")
}

/// GCS's document: the owner `me`, and these `(scope element, permission)`s.
fn google(entries: &[(&str, &str)]) -> Acl {
    let entries: String = entries
        .iter()
        .map(|(scope, permission)| format!("<Entry>{scope}<Permission>{permission}</Permission></Entry>"))
        .collect();
    let body = format!("<AccessControlList><Owner><ID>me</ID></Owner><Entries>{entries}</Entries></AccessControlList>");
    parse_acl(&body).expect("an ACL")
}

const ME: &str = "<Scope type=\"UserById\"><ID>me</ID></Scope>";

fn team(id: &str) -> String {
    format!("<Scope type=\"GroupById\"><ID>{id}</ID></Scope>")
}

fn with(headers: &[(&str, &str)]) -> Restated {
    let headers = headers.iter().map(|(name, value)| ((*name).into(), (*value).into()));
    Restated::With(headers.collect())
}

#[test]
fn what_no_grant_header_can_say_isnt_said() {
    let me = account("me");
    let write = s3(&[(&me, "FULL_CONTROL"), (&account("partner"), "WRITE")]);
    let by_mail = "<Grantee type=\"AmazonCustomerByEmail\"><EmailAddress>a@example.com</EmailAddress></Grantee>";
    let mailed = s3(&[(&me, "FULL_CONTROL"), (by_mail, "READ")]);
    let odd = s3(&[(&me, "FULL_CONTROL"), (&account("a\",id=\"b"), "READ")]);
    let nobody = s3(&[]);
    for acl in [write, mailed, odd, nobody] {
        assert_eq!(acl.restated(ObjectAcls::CannedAndGrants), Restated::CantBe, "{acl:?}");
    }
}

/// An owner who gave up full control has less than any canned ACL gives.
#[test]
fn an_owner_without_full_control_is_named_like_everybody_else() {
    let acl = s3(&[(&account("me"), "READ"), (&group(EVERYONE), "READ")]);
    let everyone = format!("id=\"me\", uri=\"{EVERYONE}\"");
    assert_eq!(
        acl.restated(ObjectAcls::CannedAndGrants),
        with(&[("x-amz-grant-read", &everyone)])
    );
    assert_eq!(acl.restated(ObjectAcls::Canned), Restated::CantBe);
}

/// MinIO's answer for every object: an owner and a grantee, both without a name.
#[test]
fn an_owner_without_a_name_is_still_the_owner() {
    let body = "<AccessControlPolicy><Owner><ID></ID></Owner><AccessControlList><Grant>\
                <Grantee xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:type=\"CanonicalUser\">\
                <Type>CanonicalUser</Type></Grantee><Permission>FULL_CONTROL</Permission></Grant>\
                </AccessControlList></AccessControlPolicy>";
    let acl = parse_acl(body).expect("an ACL");
    assert_eq!(acl.restated(ObjectAcls::Canned), Restated::ByDefault);
}

#[test]
fn google_has_canned_ones_of_its_own() {
    let everyone = "<Scope type=\"AllUsers\"/>";
    let (owners, editors, viewers) = (team("owners"), team("editors"), team("viewers"));
    let project = [
        (ME, "FULL_CONTROL"),
        (owners.as_str(), "FULL_CONTROL"),
        (editors.as_str(), "FULL_CONTROL"),
        (viewers.as_str(), "READ"),
    ];
    let restated = |entries: &[(&str, &str)]| google(entries).restated(ObjectAcls::Google);
    assert_eq!(restated(&project[..1]), with(&[("x-amz-acl", "private")]));
    assert_eq!(restated(&project), with(&[("x-amz-acl", "project-private")]));
    assert_eq!(
        restated(&[(ME, "FULL_CONTROL"), (everyone, "READ")]),
        with(&[("x-amz-acl", "public-read")])
    );
    // The team AND everyone: no canned one says both.
    let both = [&project[..], &[(everyone, "READ")]].concat();
    assert_eq!(restated(&both), Restated::CantBe);
    assert_eq!(restated(&project[..3]), Restated::CantBe);
}

#[test]
fn a_document_that_is_no_acl_is_malformed() {
    for body in ["", "the object's own bytes", "<Tagging/>", "<AccessControlPolicy/>"] {
        assert!(parse_acl(body).is_err(), "{body}");
    }
}
