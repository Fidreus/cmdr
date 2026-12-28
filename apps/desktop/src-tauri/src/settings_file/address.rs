//! Taking a password out of an address, a path, or a name. Used on the way out, where a person may
//! have typed one into the wrong field, and again on the way in, where the file could hold anything.

/// `url` without a user, a password, a query, or a fragment, or `None` when it isn't an `http(s)`
/// address. One that carries none of them comes back exactly as it was typed, so a server keeps the
/// spelling its store compares by.
pub fn web_address(url: &str) -> Option<String> {
    let mut parsed = url::Url::parse(url.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    let bare = parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.query().is_none()
        && parsed.fragment().is_none();
    if bare {
        return Some(url.trim().to_string());
    }
    parsed.set_username("").ok()?;
    parsed.set_password(None).ok()?;
    parsed.set_query(None);
    parsed.set_fragment(None);
    Some(parsed.to_string())
}

/// A server's host as typed, without the account or the password someone put before it. `None` for
/// text that isn't a plain host.
pub fn host(text: &str) -> Option<String> {
    let host = text.trim();
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let plain = !host.is_empty()
        && host.len() <= 253
        && !host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | '?' | '#' | '"' | '<' | '>'));
    plain.then(|| host.to_string())
}

/// The name an SMB share's server goes by, a Bonjour one with spaces included, without an account typed
/// before it. `None` for text that can't be a server's name.
pub fn server_name(text: &str) -> Option<String> {
    let name = text.trim();
    let name = name.rsplit_once('@').map_or(name, |(_, name)| name);
    let plain =
        !name.is_empty() && name.len() <= 253 && !name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\'));
    plain.then(|| name.to_string())
}

/// An account name without a password typed behind it: no sign-in Cmdr speaks takes a `:` in one.
pub fn account(text: &str) -> String {
    text.split_once(':').map_or(text, |(account, _)| account).to_string()
}

/// A path as Cmdr spells it (`sftp://test_user_1@testnas.local:22/srv`), without a password between the
/// account and the host. A local path comes back as it was, and so does everything after the host: a
/// folder may be called anything.
pub fn path(text: &str) -> String {
    let Some(start) = text.find("://").map(|at| at + 3) else {
        return text.to_string();
    };
    let (scheme, rest) = text.split_at(start);
    let (authority, tail) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    match authority.rsplit_once('@') {
        Some((user, host)) => format!("{scheme}{}@{host}{tail}", account(user)),
        None => text.to_string(),
    }
}

/// A name a person gave something, which older versions filled with the address they typed: without
/// the password when it reads as an address holding one.
pub fn name(text: &str) -> String {
    if text.contains("://") {
        return web_address(text).unwrap_or_else(|| path(text));
    }
    match text.split_once('@') {
        Some((user, rest)) if user.contains(':') && !user.contains(char::is_whitespace) => {
            format!("{}@{rest}", account(user))
        }
        _ => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_web_address_loses_whatever_could_be_a_secret() {
        for (typed, kept) in [
            ("https://dav.example.test/files/", "https://dav.example.test/files/"),
            ("https://dav.example.test/a b", "https://dav.example.test/a b"),
            (
                "https://u:hunter2@dav.example.test/files/",
                "https://dav.example.test/files/",
            ),
            (
                "https://dav.example.test/files/?token=hunter2",
                "https://dav.example.test/files/",
            ),
            ("http://dav.example.test:81/#hunter2", "http://dav.example.test:81/"),
        ] {
            assert_eq!(web_address(typed).as_deref(), Some(kept), "{typed}");
        }
        for refused in ["file:///etc/passwd", "javascript:alert(1)", "dav.example.test", ""] {
            assert_eq!(web_address(refused), None, "{refused}");
        }
    }

    #[test]
    fn a_host_an_account_a_path_and_a_name_lose_the_password() {
        assert_eq!(
            host("test_user_1:hunter2@testnas.local").as_deref(),
            Some("testnas.local")
        );
        assert_eq!(host("fe80::1").as_deref(), Some("fe80::1"));
        for refused in ["", "a b", "testnas.local/x", "sftp://testnas.local"] {
            assert_eq!(host(refused), None, "{refused}");
        }
        assert_eq!(server_name("test_user_1:hunter2@Test NAS").as_deref(), Some("Test NAS"));
        assert_eq!(server_name("Test NAS/public"), None);
        assert_eq!(account("test_user_1:hunter2"), "test_user_1");
        assert_eq!(
            path("sftp://test_user_1:hunter2@testnas.local:22/a@b:c"),
            "sftp://test_user_1@testnas.local:22/a@b:c"
        );
        assert_eq!(path("/Users/test_user_1/a:b@c"), "/Users/test_user_1/a:b@c");
        assert_eq!(name("test_user_1:hunter2@testnas.local"), "test_user_1@testnas.local");
        assert_eq!(
            name("https://u:hunter2@testnas.local/?key=hunter2"),
            "https://testnas.local/"
        );
        assert_eq!(name("Photos: mine @ home"), "Photos: mine @ home");
    }
}
