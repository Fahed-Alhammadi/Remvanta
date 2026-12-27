//! The pages of the outside world the app opens in the person's browser. A page of the app
//! asks by name, so nothing in a page can make the app open another address.

pub fn address(name: &str) -> Option<&'static str> {
    Some(match name {
        "help" => "https://github.com/Fahed-Alhammadi/Remvanta#readme",
        "feedback" => "https://github.com/Fahed-Alhammadi/Remvanta/issues",
        "website" => "https://fahed-alhammadi.github.io/Remvanta/",
        "source" => "https://github.com/Fahed-Alhammadi/Remvanta",
        "privacy" => "https://fahed-alhammadi.github.io/Remvanta/privacy.html",
        "releases" => remvanta_engine::update::RELEASES,
        _ => return None,
    })
}

/// The web page of the server this computer is on, or None for anything that is not a plain web address.
pub fn server_page(server: &str) -> Option<String> {
    let server = server.trim().trim_end_matches('/');
    let lower = server.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"))?;
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']');
    (!rest.is_empty() && !rest.starts_with(':') && rest.chars().all(plain)).then(|| format!("{server}/devices"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_names_open_and_all_of_them_are_https() {
        for name in ["help", "feedback", "website", "source", "privacy", "releases"] {
            assert!(address(name).is_some_and(|url| url.starts_with("https://")), "{name}");
        }
        assert_eq!(address("https://example.com"), None);
        assert_eq!(address(""), None);
    }

    #[test]
    fn only_the_address_of_a_server_is_opened() {
        assert_eq!(server_page("https://remote.example.com/").as_deref(), Some("https://remote.example.com/devices"));
        assert_eq!(server_page("http://192.0.2.7:8080").as_deref(), Some("http://192.0.2.7:8080/devices"));
        assert_eq!(server_page("http://[2001:db8::1]:8080").as_deref(), Some("http://[2001:db8::1]:8080/devices"));
        for bad in [
            "",
            "https://",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://a b",
            "https://me@evil.example",
            "https://a/b?c",
            "calc.exe",
        ] {
            assert_eq!(server_page(bad), None, "{bad}");
        }
    }
}
