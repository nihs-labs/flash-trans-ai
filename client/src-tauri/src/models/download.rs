//! Streaming HTTP download of one file into `<file>.part`, with HTTP Range
//! resume, retries with exponential backoff and cooperative cancellation.

use std::path::Path;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, RANGE};
use sha2::{Digest, Sha256};
use tokio::fs::OpenOptions;
use tokio::io::{AsyncWriteExt, BufWriter};
use tokio_util::sync::CancellationToken;

use super::catalog::HostPolicy;
use super::error::{ModelError, ModelResult};
use crate::net::{HttpClient, HttpOptions, NetError, Redirect};

#[derive(Debug, Clone, Copy)]
pub struct RetryPolicy {
    /// Retries after the first failed attempt (AC-006-12: 3).
    pub retries: u32,
    /// Delay before retry n is `base_delay * 2^(n-1)` (1s, 2s, 4s).
    pub base_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            retries: 3,
            base_delay: Duration::from_secs(1),
        }
    }
}

fn retryable(e: &ModelError) -> bool {
    matches!(e, ModelError::Network { .. })
}

pub enum Fetch {
    Done,
    Cancelled,
}

struct AttemptError {
    error: ModelError,
    progressed: bool,
}

/// HTTP client bound to the catalog's host policy and a retry policy. All
/// traffic goes through `net::HttpClient` (SPEC-027).
pub struct Downloader {
    client: HttpClient,
    retry: RetryPolicy,
}

impl Downloader {
    pub fn new(hosts: HostPolicy, retry: RetryPolicy) -> ModelResult<Self> {
        let opts = HttpOptions {
            connect_timeout: Duration::from_secs(15),
            read_timeout: Some(Duration::from_secs(30)),
            redirect: Redirect::Checked { max: 10 },
            ..HttpOptions::default()
        };
        Ok(Self {
            client: HttpClient::new(hosts, opts),
            retry,
        })
    }

    /// For tests: a client with its own network context.
    pub fn with_client(client: HttpClient, retry: RetryPolicy) -> Self {
        Self { client, retry }
    }

    /// Downloads `url` into `part` until it holds exactly `size` bytes.
    /// `on_bytes` receives the number of bytes of this file on disk after each chunk.
    pub async fn fetch_file(
        &self,
        url: &str,
        part: &Path,
        size: u64,
        token: &CancellationToken,
        on_bytes: &mut (dyn FnMut(u64) + Send),
    ) -> ModelResult<Fetch> {
        fetch_file(&self.client, url, part, size, token, self.retry, on_bytes).await
    }
}

#[allow(clippy::too_many_arguments)] // private; the public entry point is `Downloader`
async fn fetch_file(
    client: &HttpClient,
    url: &str,
    part: &Path,
    size: u64,
    token: &CancellationToken,
    retry: RetryPolicy,
    on_bytes: &mut (dyn FnMut(u64) + Send),
) -> ModelResult<Fetch> {
    client.check(url)?;
    let mut failures = 0u32;
    loop {
        let have = tokio::fs::metadata(part)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        if have == size {
            return Ok(Fetch::Done);
        }
        if have > size {
            tokio::fs::remove_file(part).await?;
            continue;
        }
        match attempt(client, url, part, have, size, token, on_bytes).await {
            Ok(fetch) => return Ok(fetch),
            Err(AttemptError { error, progressed }) => {
                if !retryable(&error) {
                    return Err(error);
                }
                // Every failed attempt counts, even one that received data, so a
                // server that keeps dropping the connection still ends in Failed
                // after `retries` retries (AC-006-12). The partial file is kept.
                let _ = progressed;
                failures += 1;
                if failures > retry.retries {
                    return Err(error);
                }
                let delay = retry.base_delay * 2u32.pow(failures - 1);
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {}
                    _ = token.cancelled() => return Ok(Fetch::Cancelled),
                }
            }
        }
    }
}

/// `Content-Range: bytes <start>-<end>/<total>` → start.
fn content_range_start(resp: &reqwest::Response) -> Option<u64> {
    let v = resp.headers().get(CONTENT_RANGE)?.to_str().ok()?;
    v.strip_prefix("bytes ")?.split('-').next()?.parse().ok()
}

async fn attempt(
    client: &HttpClient,
    url: &str,
    part: &Path,
    have: u64,
    size: u64,
    token: &CancellationToken,
    on_bytes: &mut (dyn FnMut(u64) + Send),
) -> Result<Fetch, AttemptError> {
    let fail = |error: ModelError, progressed: bool| AttemptError { error, progressed };

    let send = client.send(reqwest::Method::GET, url, |req| {
        if have > 0 {
            req.header(RANGE, format!("bytes={have}-"))
        } else {
            req
        }
    });
    let resp = tokio::select! {
        r = send => r.map_err(|e| fail(e.into(), false))?,
        _ = token.cancelled() => return Ok(Fetch::Cancelled),
    };

    // A 206 for a different offset than we asked for: the part file cannot be
    // trusted, so drop it; the retry starts from zero without a Range header.
    if resp.status() == StatusCode::PARTIAL_CONTENT && content_range_start(&resp) != Some(have) {
        tokio::fs::remove_file(part).await.ok();
        let message = "server answered a different byte range; restarting the file".to_string();
        return Err(fail(ModelError::Network { message }, false));
    }

    // 206 continues the part file; 200 (Range unsupported) restarts it (AC-006-18).
    let append = match resp.status() {
        StatusCode::PARTIAL_CONTENT => true,
        StatusCode::OK => false,
        s => {
            let message = format!("HTTP {s}");
            return Err(fail(ModelError::Network { message }, false));
        }
    };

    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(part)
        .await
        .map_err(|e| fail(e.into(), false))?;
    let mut out = BufWriter::with_capacity(256 * 1024, file);
    let mut current = if append { have } else { 0 };
    let start = current;
    on_bytes(current);

    let mut stream = resp.bytes_stream();
    loop {
        let next = tokio::select! {
            biased;
            _ = token.cancelled() => {
                out.flush().await.map_err(|e| fail(e.into(), current > start))?;
                return Ok(Fetch::Cancelled);
            }
            next = stream.next() => next,
        };
        match next {
            Some(Ok(chunk)) => {
                if current + chunk.len() as u64 > size {
                    let message = "server sent more data than expected".to_string();
                    out.flush().await.ok();
                    drop(out);
                    tokio::fs::remove_file(part).await.ok();
                    return Err(fail(ModelError::Network { message }, false));
                }
                out.write_all(&chunk)
                    .await
                    .map_err(|e| fail(e.into(), current > start))?;
                current += chunk.len() as u64;
                on_bytes(current);
            }
            Some(Err(e)) => {
                out.flush()
                    .await
                    .map_err(|e| fail(e.into(), current > start))?;
                return Err(fail(NetError::from_reqwest(&e).into(), current > start));
            }
            None => break,
        }
    }
    out.flush()
        .await
        .map_err(|e| fail(e.into(), current > start))?;
    if current < size {
        let message = "connection closed before the file was complete".to_string();
        return Err(fail(ModelError::Network { message }, current > start));
    }
    Ok(Fetch::Done)
}

/// SHA-256 of a file as lowercase hex, computed off the async runtime.
/// Returns `None` if `token` is cancelled while hashing (checked every 1MB).
pub async fn sha256_file(path: &Path, token: &CancellationToken) -> ModelResult<Option<String>> {
    let path = path.to_path_buf();
    let token = token.clone();
    tokio::task::spawn_blocking(move || -> std::io::Result<Option<String>> {
        use std::io::Read;
        let mut f = std::fs::File::open(path)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            if token.is_cancelled() {
                return Ok(None);
            }
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        Ok(Some(hex::encode(hasher.finalize())))
    })
    .await
    .map_err(|e| std::io::Error::other(e.to_string()))?
    .map_err(Into::into)
}
