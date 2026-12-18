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
        ApiError {
            status: 0,
            code: code.to_owned(),
            message: message.to_owned(),
        }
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
        Api {
            http,
            base: format!("{}/api/v1", server.trim_end_matches('/')),
        }
    }

    pub async fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        auth: &Auth,
    ) -> Result<Value, ApiError> {
        let method = reqwest::Method::from_bytes(method.as_bytes())
            .map_err(|_| ApiError::new("BAD_METHOD", "bad method"))?;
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
        let response = request.send().await.map_err(|_| {
            ApiError::new(
                "UNREACHABLE",
                "Cannot reach your server. Check the connection and try again.",
            )
        })?;
        let status = response.status().as_u16();
        let bytes = response
            .bytes()
            .await
            .map_err(|_| ApiError::new("UNREACHABLE", "The connection to your server was lost."))?;
        let value: Value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        if (200..300).contains(&status) {
            return Ok(value);
        }
        let error = &value["error"];
        Err(ApiError {
            status,
            code: error["code"].as_str().unwrap_or("ERROR").to_owned(),
            message: error["message"]
                .as_str()
                .unwrap_or("Something went wrong.")
                .to_owned(),
        })
    }

    pub async fn get(&self, path: &str, auth: &Auth) -> Result<Value, ApiError> {
        self.call("GET", path, None, auth).await
    }

    pub async fn post(&self, path: &str, body: Value, auth: &Auth) -> Result<Value, ApiError> {
        self.call("POST", path, Some(body), auth).await
    }
}
