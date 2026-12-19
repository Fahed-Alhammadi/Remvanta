//! The HTTP side of the server, as an app uses it.

use std::time::Duration;

use serde_json::Value;

#[derive(Debug, Clone)]
pub struct ApiError {
    /// 0 when the server could not be reached at all.
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl std::error::Error for ApiError {}

impl ApiError {
    pub fn new(code: &str, message: &str) -> Self {
        ApiError { status: 0, code: code.to_owned(), message: message.to_owned() }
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
        let response = request
            .send()
            .await
            .map_err(|_| ApiError::new("UNREACHABLE", "Cannot reach your server. Check the connection and try again."))?;
        let status = response.status().as_u16();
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

#[cfg(test)]
mod tests {
    use super::is_own_network;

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
