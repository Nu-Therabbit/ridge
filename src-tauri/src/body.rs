//! Reads an answer from the network up to a limit. Content-Length is missing on chunked replies and can be wrong, so the bytes are
//! counted as they arrive instead of buffering a huge reply first.

use serde::de::DeserializeOwned;

/// Far more than any of the JSON services Ridge asks sends.
pub const JSON_MAX: usize = 8 * 1024 * 1024;

#[derive(Debug)]
pub enum Fail {
    TooLarge,
    Net(reqwest::Error),
    /// Not the JSON it should be.
    Unreadable,
}

/// The whole body, at most `max` bytes.
pub async fn read(mut r: reqwest::Response, max: usize) -> Result<Vec<u8>, Fail> {
    if r.content_length().is_some_and(|n| n > max as u64) {
        return Err(Fail::TooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = r.chunk().await.map_err(Fail::Net)? {
        if body.len() + chunk.len() > max {
            return Err(Fail::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub async fn json<T: DeserializeOwned>(r: reqwest::Response) -> Result<T, Fail> {
    serde_json::from_slice(&read(r, JSON_MAX).await?).map_err(|_| Fail::Unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// Answers one request with `head`, then `chunk` until the reader hangs up or `chunks` are out; returns how many went out.
    fn serve(head: &'static str, chunk: Vec<u8>, chunks: usize) -> (String, std::thread::JoinHandle<usize>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let sent = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let _ = s.read(&mut [0u8; 4096]);
            s.write_all(head.as_bytes()).unwrap();
            (0..chunks).take_while(|_| s.write_all(&chunk).is_ok()).count()
        });
        (url, sent)
    }

    fn fetch(url: &str, max: usize) -> Result<Vec<u8>, Fail> {
        tauri::async_runtime::block_on(async { read(reqwest::Client::builder().no_proxy().build().unwrap().get(url).send().await.unwrap(), max).await })
    }

    #[test]
    fn a_reply_without_a_length_stops_at_the_limit() {
        let mut chunk = b"10000\r\n".to_vec();
        chunk.extend(vec![b'x'; 0x10000]);
        chunk.extend(b"\r\n");
        // 256 MB if it were read to the end.
        let (url, sent) = serve("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n", chunk, 4096);
        assert!(matches!(fetch(&url, 100_000), Err(Fail::TooLarge)));
        assert!(sent.join().unwrap() < 4096, "the rest was read as well");
    }

    #[test]
    fn a_stated_length_over_the_limit_is_not_read_and_a_cut_reply_is_an_error() {
        let (url, _) = serve("HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n", b"hello world".to_vec(), 1);
        assert!(matches!(fetch(&url, 10), Err(Fail::TooLarge)));
        let (url, _) = serve("HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n", b"hello world".to_vec(), 1);
        assert_eq!(fetch(&url, 11).unwrap(), b"hello world");
        let (url, _) = serve("HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n", b"hello".to_vec(), 1);
        assert!(matches!(fetch(&url, 11), Err(Fail::Net(_))));
    }
}
