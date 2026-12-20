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
}
