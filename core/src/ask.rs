//! Requests to servers. `ask_web.rs` does the same where the core runs in a web engine.
use std::io::Read;
use std::sync::LazyLock;
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    #[cfg(windows)]
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    #[cfg(not(windows))]
    let tls = TlsConfig::builder().provider(TlsProvider::Rustls).root_certs(RootCerts::WebPki).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .user_agent("IPanaTV/1.0")
        .build()
        .into()
});

pub struct Request {
    request: ureq::http::request::Builder,
    bare: bool,
    limit: Option<Duration>,
    silence: Option<Duration>,
}

impl Request {
    pub fn new(method: &str, url: &str) -> Self {
        Self { request: ureq::http::Request::builder().method(method).uri(url), bare: matches!(method, "GET" | "DELETE"), limit: None, silence: None }
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.request = self.request.header(name, value);
        self
    }

    /// So long everything may take.
    pub fn within(mut self, limit: Duration) -> Self {
        self.limit = Some(limit);
        self
    }

    /// So long the server may be silent.
    pub fn silence(mut self, silence: Duration) -> Self {
        self.silence = Some(silence);
        self
    }

    /// What is wrong never includes the address, because that usually contains the login.
    pub fn send(self, body: &[u8]) -> Result<Response, String> {
        let bad = |_| "the link isn't valid".to_string();
        let answer = if body.is_empty() && self.bare {
            let mut set = AGENT.configure_request(self.request.body(()).map_err(bad)?).timeout_global(self.limit);
            if self.silence.is_some() {
                set = set.timeout_per_read(self.silence).timeout_recv_response(self.silence);
            }
            AGENT.run(set.build())
        } else {
            AGENT.run(AGENT.configure_request(self.request.body(body).map_err(bad)?).timeout_global(self.limit).build())
        };
        let answer = answer.map_err(|e| reason(&e))?;
        Ok(Response { status: answer.status().as_u16(), url: ureq::ResponseExt::get_uri(&answer).to_string(), answer })
    }
}

fn reason(e: &ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => "the server didn't answer in time",
        ureq::Error::HostNotFound => "the server wasn't found. Check the address",
        ureq::Error::ConnectionFailed | ureq::Error::Io(_) => "couldn't connect to the server",
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => "the link isn't valid",
        #[cfg(windows)]
        ureq::Error::NativeTls(_) => "a secure connection failed",
        #[cfg(not(windows))]
        ureq::Error::Rustls(_) => "a secure connection failed",
        ureq::Error::Tls(_) => "a secure connection failed",
        _ => "network error",
    }
    .to_string()
}

pub struct Response {
    pub status: u16,
    /// Where the answer came from in the end.
    pub url: String,
    answer: ureq::http::Response<ureq::Body>,
}

impl Response {
    /// A header, or nothing.
    pub fn header(&self, name: &str) -> &str {
        self.answer.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
    }

    pub fn is_good(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn into_reader(self) -> impl Read + Send + 'static {
        self.answer.into_body().into_reader()
    }
}
