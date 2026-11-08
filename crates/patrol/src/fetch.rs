//! Downloads for the sync: over HTTPS only, with no credentials, each body
//! written to a file as it comes. A test gives its own [`Fetch`], so no
//! test reaches the network.

use std::io::Write;
use std::path::Path;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use hyper::Request;
use hyper::header::{self, HeaderValue};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;

/// What a download gave.
#[derive(Debug, PartialEq, Eq)]
pub enum Got {
    /// The body is in the file; the server's tag for it, when it gave one.
    Fresh { etag: Option<String> },
    /// The server says the copy with that tag is current; nothing written.
    NotModified,
}

pub trait Fetch {
    /// `url` into the file `to`. With `etag`, the server may answer that
    /// nothing changed. Anything but a body or "not modified" is an error.
    fn get(&self, url: &str, etag: Option<&str>, to: &Path) -> Result<Got, String>;
}

/// The longest one download may take: OSV's npm file is a few hundred MB.
const TIMEOUT: Duration = Duration::from_secs(1800);
const REDIRECTS: usize = 5;

/// The real downloads.
pub struct Https {
    rt: tokio::runtime::Runtime,
    client: Client<HttpsConnector<HttpConnector>, Empty<Bytes>>,
}

impl Https {
    pub fn new() -> Result<Https, String> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("a runtime for the downloads: {e}"))?;
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_only()
            .enable_http1()
            .build();
        Ok(Https {
            rt,
            client: Client::builder(TokioExecutor::new()).build(https),
        })
    }
}

impl Fetch for Https {
    fn get(&self, url: &str, etag: Option<&str>, to: &Path) -> Result<Got, String> {
        self.rt.block_on(async {
            tokio::time::timeout(TIMEOUT, self.download(url, etag, to))
                .await
                .map_err(|_| format!("{url}: no answer in {} minutes", TIMEOUT.as_secs() / 60))?
        })
    }
}

impl Https {
    async fn download(&self, url: &str, etag: Option<&str>, to: &Path) -> Result<Got, String> {
        let mut at = url.to_owned();
        for _ in 0..=REDIRECTS {
            if !at.starts_with("https://") {
                return Err(format!("{url}: led to {at}, which is not https"));
            }
            let mut req = Request::get(&at).header(header::USER_AGENT, "industry-patrol");
            if let Some(tag) = etag {
                let v = HeaderValue::from_str(tag).map_err(|_| format!("{url}: a bad etag"))?;
                req = req.header(header::IF_NONE_MATCH, v);
            }
            let req = req.body(Empty::new()).map_err(|e| format!("{url}: {e}"))?;
            let res = self
                .client
                .request(req)
                .await
                .map_err(|e| format!("{at}: {e}"))?;
            let status = res.status().as_u16();
            match status {
                200 => {
                    let tag = res
                        .headers()
                        .get(header::ETAG)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned);
                    let mut f =
                        std::fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
                    let mut body = res.into_body();
                    while let Some(frame) = body.frame().await {
                        let frame = frame.map_err(|e| format!("{at}: broke off: {e}"))?;
                        if let Ok(data) = frame.into_data() {
                            f.write_all(&data)
                                .map_err(|e| format!("{}: {e}", to.display()))?;
                        }
                    }
                    f.sync_all().map_err(|e| format!("{}: {e}", to.display()))?;
                    return Ok(Got::Fresh { etag: tag });
                }
                304 if etag.is_some() => return Ok(Got::NotModified),
                301 | 302 | 303 | 307 | 308 => {
                    at = res
                        .headers()
                        .get(header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                        .ok_or_else(|| format!("{at}: a redirect without a location"))?
                        .to_owned();
                }
                _ => return Err(format!("{at}: answered {status}")),
            }
        }
        Err(format!("{url}: more than {REDIRECTS} redirects"))
    }
}
