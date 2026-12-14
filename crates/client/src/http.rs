//! A blocking `reqwest` transport for [`crate::proto`]. TLS is rustls on
//! ring, with the platform's certificate verifier. Blocking: don't call it
//! from inside an async runtime (spawn a thread).

use std::io::Read;
use std::time::Duration;

use crate::build_info;
use crate::patterns::{Operation, Step};
use crate::proto::{Method, Request, Response};

/// Any transport failure.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Default cap on a response body: 64 KiB, above the default blob limit.
pub const MAX_BODY: u64 = 64 * 1024;

/// Sends [`Request`]s to one server.
#[derive(Debug, Clone)]
pub struct Http {
    client: reqwest::blocking::Client,
    base: String,
    /// Longest response body accepted, in bytes; raise it for a server
    /// whose maximum blob size is larger.
    pub max_body: u64,
}

impl Http {
    /// A transport for the server at `base`, e.g. `https://example.org`
    /// (request paths, `/ddd/v1/…`, are appended).
    pub fn new(base: &str) -> reqwest::Result<Http> {
        // ring has no post-quantum key exchange, hence the deprecation; it
        // keeps aws-lc out of the build. Installing fails only if a provider
        // is already installed, which is fine.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        Ok(Http {
            client: reqwest::blocking::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            base: base.trim_end_matches('/').into(),
            max_body: MAX_BODY,
        })
    }

    /// Send a request; any status is a [`Response`]. A body over
    /// [`Http::max_body`] is an error.
    pub fn send(&self, req: Request) -> Result<Response, BoxError> {
        let url = format!("{}{}", self.base, req.path);
        // A HEAD's Content-Length is the blob's size, not a body.
        let head = req.method == Method::Head;
        let mut builder = match req.method {
            Method::Get => self.client.get(url),
            Method::Head => self.client.head(url),
            Method::Put => self.client.put(url).body(req.body),
        };
        for (name, value) in req.headers {
            builder = builder.header(name, value);
        }
        read_response(builder.send()?, head, self.max_body)
    }

    /// Fetch operational build metadata, independently of protocol capabilities.
    pub fn info(&self) -> Result<Response, BoxError> {
        let url = format!("{}{}", self.base, build_info::PATH);
        let resp = self
            .client
            .get(url)
            .header("cache-control", "no-cache")
            .timeout(Duration::from_secs(10))
            .send()?;
        read_response(resp, false, build_info::MAX_BODY as u64)
    }

    /// Run a pattern operation to the end.
    pub fn run<O: Operation>(&self, mut op: O) -> Result<O::Output, BoxError> {
        loop {
            let resp = self.send(op.request())?;
            match op.read(&resp)? {
                Step::Next(next) => op = next,
                Step::Done(out) => return Ok(out),
            }
        }
    }
}

fn read_response(
    resp: reqwest::blocking::Response,
    head: bool,
    max_body: u64,
) -> Result<Response, BoxError> {
    let too_large = || format!("response body over {max_body} bytes").into();
    if !head && resp.content_length().is_some_and(|n| n > max_body) {
        return Err(too_large());
    }
    let status = resp.status().as_u16();
    let headers = resp
        .headers()
        .iter()
        .filter_map(|(n, v)| Some((n.as_str().into(), v.to_str().ok()?.into())))
        .collect();
    let mut body = Vec::new();
    resp.take(max_body.saturating_add(1))
        .read_to_end(&mut body)?;
    if body.len() as u64 > max_body {
        return Err(too_large());
    }
    Ok(Response {
        status,
        headers,
        body,
    })
}
