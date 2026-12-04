use wstd::http::{Body, Client, Method, Request};
use wstd::runtime::block_on;

use crate::archive::MAX_TOTAL_BYTES;

const MAX_REDIRECTS: usize = 5;

pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

/// GET that follows redirects and fails on a non-2xx status.
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    let mut url = url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        let request = build(Method::GET, &url, &[], Body::empty())?;
        let (status, location, body) = send(request)?;
        if (300..400).contains(&status) {
            url = location.ok_or_else(|| format!("redirect ({status}) without location"))?;
            continue;
        }
        if !(200..300).contains(&status) {
            return Err(format!("download of {url} failed with status {status}"));
        }
        return Ok(body);
    }
    Err(format!("more than {MAX_REDIRECTS} redirects"))
}

pub fn post_json(
    url: &str,
    headers: &[(&str, &str)],
    body: Vec<u8>,
) -> Result<HttpResponse, String> {
    let mut headers = headers.to_vec();
    headers.push(("content-type", "application/json"));
    let request = build(Method::POST, url, &headers, Body::from(body))?;
    let (status, _, body) = send(request)?;
    Ok(HttpResponse { status, body })
}

fn build(
    method: Method,
    url: &str,
    headers: &[(&str, &str)],
    body: Body,
) -> Result<Request<Body>, String> {
    let builder = headers
        .iter()
        .fold(Request::builder().method(method).uri(url), |b, (k, v)| {
            b.header(*k, *v)
        });
    builder
        .body(body)
        .map_err(|e| format!("invalid request for {url}: {e}"))
}

fn send(request: Request<Body>) -> Result<(u16, Option<String>, Vec<u8>), String> {
    block_on(async {
        let mut response = Client::new()
            .send(request)
            .await
            .map_err(|e| format!("request failed: {e}"))?;
        let status = response.status().as_u16();
        let location = response
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        if response
            .body()
            .content_length()
            .is_some_and(|n| n > MAX_TOTAL_BYTES)
        {
            return Err(format!("response larger than {MAX_TOTAL_BYTES} bytes"));
        }
        let body = response
            .body_mut()
            .contents()
            .await
            .map_err(|e| format!("cannot read response body: {e}"))?
            .to_vec();
        Ok((status, location, body))
    })
}
