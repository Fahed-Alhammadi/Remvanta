//! The HTTP side of the server, as an app uses it.

use std::time::Duration;

use serde_json::Value;

#[derive(Debug, Clone)]
pub struct ApiError {
    /// 0 when the server could not be reached at all.
    pub status: u16,
    pub code: String,
    pub message: String,
    /// No connection to the server came about, so it cannot have done anything.
    pub not_sent: bool,
    /// Seconds the server asks to wait (`Retry-After`), when it says so.
    pub retry_after: Option<u64>,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl std::error::Error for ApiError {}

impl ApiError {
    pub fn new(code: &str, message: &str) -> Self {
        ApiError { status: 0, code: code.to_owned(), message: message.to_owned(), not_sent: false, retry_after: None }
    }
}

/// Who a call is made as. The device token says which installation; the access token says
/// which person.
#[derive(Debug, Clone, Default)]
pub struct Auth {
    pub device_token: Option<String>,
    pub access_token: Option<String>,
}

#[derive(Clone)]
pub struct Api {
    http: reqwest::Client,
    base: String,
}

impl Api {
    pub fn new(server: &str) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("Remvanta/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("the HTTP client");
        Api { http, base: format!("{}/api/v1", server.trim_end_matches('/')) }
    }

    /// For a server that is not known yet: it goes nowhere but to the address the person typed. A
    /// redirect could lead from https to an address where anybody can answer.
    pub fn strict(server: &str) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("Remvanta/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("the HTTP client");
        Api { http, ..Api::new(server) }
    }

    pub async fn call(&self, method: &str, path: &str, body: Option<Value>, auth: &Auth) -> Result<Value, ApiError> {
        let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|_| ApiError::new("BAD_METHOD", "bad method"))?;
        let mut request = self.http.request(method, format!("{}{}", self.base, path));
        if let Some(token) = &auth.device_token {
            request = request.bearer_auth(token);
        }
        if let Some(token) = &auth.access_token {
            request = request.header("X-Remvanta-Access-Token", token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(|error| ApiError {
            not_sent: error.is_connect(),
            ..ApiError::new("UNREACHABLE", "Cannot reach your server. Check the connection and try again.")
        })?;
        let status = response.status().as_u16();
        if response.status().is_redirection() {
            let to = response
                .headers()
                .get("location")
                .and_then(|to| to.to_str().ok())
                .and_then(|to| to.split("/api/v1").next())
                .unwrap_or_default();
            return Err(ApiError {
                status,
                ..ApiError::new(
                    "REDIRECTED",
                    &format!(
                        "This address leads to another one{}. Type that address.",
                        if to.is_empty() { String::new() } else { format!(": {to}") }
                    ),
                )
            });
        }
        let retry_after = response.headers().get("retry-after").and_then(|wait| wait.to_str().ok()?.trim().parse().ok());
        let bytes = response.bytes().await.map_err(|_| ApiError::new("UNREACHABLE", "The connection to your server was lost."))?;
        let value: Value = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) };
        if (200..300).contains(&status) {
            return Ok(value);
        }
        let error = &value["error"];
        Err(ApiError {
            status,
            code: error["code"].as_str().unwrap_or("ERROR").to_owned(),
            message: error["message"].as_str().unwrap_or("Something went wrong.").to_owned(),
            not_sent: false,
            retry_after,
        })
    }

    pub async fn get(&self, path: &str, auth: &Auth) -> Result<Value, ApiError> {
        self.call("GET", path, None, auth).await
    }

    pub async fn post(&self, path: &str, body: Value, auth: &Auth) -> Result<Value, ApiError> {
        self.call("POST", path, Some(body), auth).await
    }
}

/// Whether a host is on the person's own network, where a server may be reached over plain
/// http: this computer, a private or link-local address, a name without a dot (as a router
/// or Docker gives) or a name under a suffix kept for local use. Everything else is taken
/// to be reached across the internet and needs https.
pub fn is_own_network(host: &url::Host<&str>) -> bool {
    match host {
        url::Host::Ipv4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        url::Host::Ipv6(ip) => {
            let first = ip.segments()[0];
            // Loopback, unique local (fc00::/7) and link-local (fe80::/10).
            ip.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
        }
        url::Host::Domain(name) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            !name.is_empty()
                && (!name.contains('.')
                    || [".local", ".lan", ".home", ".internal", ".home.arpa", ".localhost", ".test"]
                        .iter()
                        .any(|suffix| name.ends_with(suffix)))
        }
    }
}

/// A refusal a person can act on: a code for the app and a sentence for the person.
pub type Refusal = (&'static str, &'static str);

/// A server from before computers could ask to be added.
pub const SERVER_TOO_OLD: Refusal = ("SERVER_TOO_OLD", "This server is too old for this app. Update the server first, then try again.");

/// A server address as a person types it, cleaned (no spaces, no slash at the end) and
/// checked: http or https, nothing after the path, and plain http only on the own network.
/// Sign-in and session traffic over plain http can be read by whoever carries it. On the
/// person's own network that is their choice; across the internet it is refused.
pub fn server_address(text: &str) -> Result<String, Refusal> {
    let url = text.trim().trim_end_matches('/').to_owned();
    let bad = ("BAD_ADDRESS", "Enter the server's address, starting with https://");
    let parsed = url::Url::parse(&url).map_err(|_| bad)?;
    if !matches!(parsed.scheme(), "https" | "http") || parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(bad);
    }
    let host = parsed.host().ok_or(bad)?;
    if parsed.scheme() == "http" && !is_own_network(&host) {
        return Err((
            "INSECURE_ADDRESS",
            "An address that starts with http:// is accepted only for a server on your own network. For this server use https://",
        ));
    }
    Ok(url)
}

/// A server address as a person types it where only the address is asked for: `https://` may
/// be left out.
pub fn typed_address(text: &str) -> Result<String, Refusal> {
    let text = text.trim();
    if text.is_empty() || text.contains("://") { server_address(text) } else { server_address(&format!("https://{text}")) }
}

/// The one line the console shows for adding a computer: the server's address, a `#`, and
/// a one-time code. Gives the address and the code. People paste it with spaces, a line
/// end, or the quotes a chat program put around it.
pub fn parse_join_line(line: &str) -> Result<(String, String), Refusal> {
    let bad = ("BAD_LINE", "Paste the whole line from the console: the server's address, a #, and the code.");
    let line = line.trim().trim_matches(|c| matches!(c, '"' | '\'' | '`' | '\u{201c}' | '\u{201d}')).trim();
    let (address, code) = line.rsplit_once('#').ok_or(bad)?;
    let (address, code) = (address.trim(), code.trim());
    if address.is_empty() || code.is_empty() {
        return Err(bad);
    }
    Ok((server_address(address)?, code.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::{Api, Auth, is_own_network, parse_join_line, server_address, typed_address};
    use crate::testserver::{Answer, TestServer};

    #[test]
    fn the_server_says_how_long_to_wait() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        for (said, understood) in [(Some("42"), Some(42)), (Some("Wed, 21 Oct 2026 07:28:00 GMT"), None), (None, None)] {
            let server = TestServer::start(move |_, _| {
                let answer = Answer::error(429, "RATE_LIMITED");
                if let Some(said) = said { answer.with("Retry-After", said) } else { answer }
            });
            let error = runtime.block_on(Api::new(&server.address).get("/me", &Auth::default())).unwrap_err();
            assert_eq!((error.status, error.retry_after), (429, understood), "{said:?}");
        }
    }

    #[test]
    fn a_pasted_line_gives_the_server_and_the_code() {
        let good = ("https://remvanta.example.com".to_owned(), "ABCD-EFGH-2345-QRST-UVWX".to_owned());
        assert_eq!(parse_join_line("https://remvanta.example.com#ABCD-EFGH-2345-QRST-UVWX"), Ok(good.clone()));
        // As people paste it: spaces, a line end, quotes from a chat, a slash after the name.
        assert_eq!(parse_join_line("  \"https://remvanta.example.com/#ABCD-EFGH-2345-QRST-UVWX\" \r\n"), Ok(good.clone()));
        assert_eq!(parse_join_line("'https://remvanta.example.com# ABCD-EFGH-2345-QRST-UVWX '"), Ok(good));
        // A server on the own network may be plain http, with a port and a path.
        assert_eq!(parse_join_line("http://192.168.1.20:8080/rv#CODE"), Ok(("http://192.168.1.20:8080/rv".to_owned(), "CODE".to_owned())));
        // Not a whole line.
        for bad in [
            "",
            "https://remvanta.example.com",
            "ABCD-EFGH-2345-QRST-UVWX",
            "https://remvanta.example.com#",
            "#CODE",
            "https://remvanta.example.com#  ",
        ] {
            assert_eq!(parse_join_line(bad).unwrap_err().0, "BAD_LINE", "{bad}");
        }
        // The address part is held to the same rules as a typed address.
        assert_eq!(parse_join_line("http://remvanta.example.com#CODE").unwrap_err().0, "INSECURE_ADDRESS");
        assert_eq!(parse_join_line("ftp://remvanta.example.com#CODE").unwrap_err().0, "BAD_ADDRESS");
        assert_eq!(parse_join_line("https://remvanta.example.com/x#y#CODE").unwrap_err().0, "BAD_ADDRESS");
        assert_eq!(parse_join_line("https://remvanta.example.com/?a=b#CODE").unwrap_err().0, "BAD_ADDRESS");
    }

    #[test]
    fn a_typed_address_is_cleaned_and_checked() {
        assert_eq!(server_address(" https://remvanta.example.com/ "), Ok("https://remvanta.example.com".to_owned()));
        assert_eq!(server_address("http://nas:8080"), Ok("http://nas:8080".to_owned()));
        assert_eq!(server_address("remvanta.example.com").unwrap_err().0, "BAD_ADDRESS");
        assert_eq!(server_address("http://203.0.113.5").unwrap_err().0, "INSECURE_ADDRESS");
    }

    #[test]
    fn https_may_be_left_out_of_a_typed_address() {
        assert_eq!(typed_address(" remvanta.example.com/ "), Ok("https://remvanta.example.com".to_owned()));
        assert_eq!(typed_address("nas:8443"), Ok("https://nas:8443".to_owned()));
        assert_eq!(typed_address("http://192.168.1.20:8080"), Ok("http://192.168.1.20:8080".to_owned()));
        assert_eq!(typed_address("http://remvanta.example.com").unwrap_err().0, "INSECURE_ADDRESS");
        assert_eq!(typed_address("").unwrap_err().0, "BAD_ADDRESS");
        assert_eq!(typed_address("ftp://remvanta.example.com").unwrap_err().0, "BAD_ADDRESS");
    }

    fn own(address: &str) -> bool {
        let url = url::Url::parse(address).unwrap();
        is_own_network(&url.host().unwrap())
    }

    #[test]
    fn plain_http_is_for_the_own_network_only() {
        for address in [
            "http://127.0.0.1:8080",
            "http://localhost:8080",
            "http://192.168.1.20:8080",
            "http://10.0.0.5",
            "http://172.16.4.4",
            "http://169.254.10.10",
            "http://[::1]:8080",
            "http://[fd12:3456::1]",
            "http://[fe80::1]",
            "http://nas:8080",
            "http://remvanta.local",
            "http://server.lan",
            "http://box.home.arpa",
        ] {
            assert!(own(address), "{address} is on the own network");
        }
        for address in
            ["http://remvanta.example.com", "http://203.0.113.10:8080", "http://172.32.0.1", "http://[2001:db8::1]", "http://example.com."]
        {
            assert!(!own(address), "{address} is reached across the internet");
        }
    }
}
