//! The HTTP a Custom provider's script is allowed: HTTPS to the site's host and the hosts the user added, never to an address
//! on this PC or its network unless the user allowed that, and never past a redirect.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use reqwest::Url;
use serde_json::{json, Map, Value};

const MAX_REQUESTS: usize = 16;
const MAX_BODY: usize = 1_000_000;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(8);

pub struct Outgoing {
    pub post: bool,
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

pub struct Incoming {
    pub status: u16,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// DNS and the wire, apart so tests can stand in for both.
pub trait Net: Send + Sync + 'static {
    fn resolve(&self, host: &str, port: u16, timeout: Duration) -> Result<Vec<IpAddr>, String>;
    /// Sends to one of `addrs` and nowhere else, follows no redirect, and reads at most `MAX_BODY` bytes of the answer.
    fn send(&self, request: &Outgoing, addrs: &[IpAddr], timeout: Duration) -> Result<Incoming, String>;
}

/// A host as URLs spell it (lower case, punycode, an IPv6 address in brackets), from what the user typed: a name or a whole URL.
pub fn host_of(text: &str) -> Option<String> {
    let text = text.trim();
    let url = if text.contains("://") { Url::parse(text).ok()? } else { Url::parse(&format!("https://{text}")).ok()? };
    let host = url.host_str()?.trim_end_matches('.').to_owned();
    (!host.is_empty()).then_some(host)
}

/// Whether an address is on this PC, its network, or otherwise not a public server.
pub fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => private_v4(v4),
        IpAddr::V6(v6) => private_v6(v6),
    }
}

fn private_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || a == 0
        || a >= 240
        || (a == 100 && (64..128).contains(&b)) // carrier-grade NAT, and Tailscale
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
}

fn private_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    let embedded = |hi: u16, lo: u16| private_v4(Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8));
    // Only global unicast (2000::/3) is a public server; the ways to write an IPv4 address inside IPv6 are read as that address.
    if let Some(v4) = ip.to_ipv4_mapped() {
        return private_v4(v4);
    }
    if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return embedded(s[6], s[7]);
    }
    if s[0] == 0x2002 {
        return embedded(s[1], s[2]);
    }
    if s[0] & 0xe000 != 0x2000 {
        return true;
    }
    (s[0] == 0x2001 && s[1] == 0) || (s[0] == 0x2001 && s[1] == 0xdb8) // Teredo, documentation
}

/// The rules for one run of one provider's script.
pub struct Gate<N: Net> {
    net: N,
    hosts: BTreeSet<String>,
    allow_private: bool,
    used: AtomicUsize,
}

impl<N: Net> Gate<N> {
    pub fn new(net: N, site: &str, extra: &[String], allow_private: bool) -> Self {
        let hosts = std::iter::once(site).chain(extra.iter().map(String::as_str)).filter_map(host_of).collect();
        Gate { net, hosts, allow_private, used: AtomicUsize::new(0) }
    }

    /// Answers one request from the engine: `{method, url, options}` in, `{status, headers, body}` or `{error}` out, as JSON.
    pub fn answer(&self, request: &str, left: Duration) -> String {
        match self.perform(request, left) {
            Ok(answer) => answer,
            Err(error) => json!({ "error": error }),
        }
        .to_string()
    }

    fn perform(&self, request: &str, left: Duration) -> Result<Value, String> {
        // A refused request counts too, so a script cannot probe for what is allowed for free.
        if self.used.fetch_add(1, Ordering::SeqCst) >= MAX_REQUESTS {
            return Err(format!("A script may send {MAX_REQUESTS} requests per read."));
        }
        let request: Value = serde_json::from_str(request).map_err(|_| "The request could not be read.".to_owned())?;
        let started = std::time::Instant::now();
        let url = Url::parse(request["url"].as_str().unwrap_or_default()).map_err(|_| "The address is not a URL.".to_owned())?;
        if url.scheme() != "https" {
            return Err("Only https:// addresses are allowed.".into());
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err("An address must not carry a user name or password.".into());
        }
        let host = url.host_str().map(|h| h.trim_end_matches('.').to_owned()).ok_or("The address has no host.")?;
        if !self.hosts.contains(&host) {
            return Err(format!("{host} is not an allowed host. Add it to this provider's hosts if the script should reach it."));
        }
        let options = &request["options"];
        let post = request["method"] == "POST";
        let mut headers = Vec::new();
        match &options["headers"] {
            Value::Null => {}
            Value::Object(map) => {
                for (name, value) in map {
                    let value = value.as_str().ok_or(format!("The {name} header must be a string."))?;
                    if name.eq_ignore_ascii_case("host") || name.eq_ignore_ascii_case("content-length") || name.eq_ignore_ascii_case("transfer-encoding") {
                        return Err(format!("The {name} header cannot be set."));
                    }
                    if value.contains(['\r', '\n']) || name.contains(['\r', '\n']) {
                        return Err(format!("The {name} header must be one line."));
                    }
                    headers.push((name.clone(), value.to_owned()));
                }
            }
            _ => return Err("headers must be an object.".into()),
        }
        let body = match (&options["body"], post) {
            (Value::Null, _) | (_, false) => None,
            (value, true) => {
                let (kind, text) = match value {
                    Value::String(s) => ("text/plain; charset=utf-8", s.clone()),
                    other => ("application/json", other.to_string()),
                };
                if text.len() > MAX_BODY {
                    return Err("The request body is larger than 1 MB.".into());
                }
                if !headers.iter().any(|(n, _)| n.eq_ignore_ascii_case("content-type")) {
                    headers.push(("Content-Type".into(), kind.into()));
                }
                Some(text.into_bytes())
            }
        };
        let asked = match &options["timeout"] {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        };
        let timeout = asked.filter(|ms| ms.is_finite()).map_or(DEFAULT_TIMEOUT, |ms| Duration::from_millis(ms.clamp(100.0, 10_000.0) as u64)).min(left);
        if timeout.is_zero() {
            return Err("No time is left for another request.".into());
        }
        let port = url.port_or_known_default().unwrap_or(443);
        let addrs = match host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
            Ok(ip) => vec![ip],
            Err(_) => self.net.resolve(&host, port, timeout)?,
        };
        if addrs.is_empty() {
            return Err(format!("{host} has no address."));
        }
        // All of them: a name that answers with a public address and a private one is refused whole.
        if !self.allow_private && addrs.iter().any(|ip| is_private(*ip)) {
            return Err(format!("{host} is on this PC or its network. Allow local addresses for this provider if the script should reach it."));
        }
        let left = timeout.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Err("The request timed out.".into());
        }
        let answer = self.net.send(&Outgoing { post, url, headers, body }, &addrs, left)?;
        if (300..400).contains(&answer.status) {
            return Err(format!("The server answered with a redirect ({}), which is not followed.", answer.status));
        }
        if answer.body.len() > MAX_BODY {
            return Err("The answer is larger than 1 MB.".into());
        }
        let mut out = Map::new();
        for (name, value) in answer.headers {
            match out.get_mut(&name) {
                Some(Value::String(seen)) => {
                    seen.push_str(", ");
                    seen.push_str(&value);
                }
                _ => {
                    out.insert(name, Value::String(value));
                }
            }
        }
        let mut body = String::from_utf8_lossy(&answer.body).into_owned();
        if let Some(picked) = pick(&body, &options["pick"]) {
            body = picked;
        }
        Ok(json!({ "status": answer.status, "headers": out, "body": body }))
    }
}

/// BrimDeck's `pick: {path, fields}`: the array at `path` in a JSON answer, each entry with only `fields`; `null` when there is no array.
fn pick(body: &str, spec: &Value) -> Option<String> {
    let spec = spec.as_object()?;
    let fields: Vec<&str> = spec.get("fields")?.as_array()?.iter().filter_map(Value::as_str).take(20).collect();
    let whole: Value = serde_json::from_str(body).ok()?;
    let mut node = &whole;
    for part in spec.get("path").and_then(Value::as_str).unwrap_or_default().split('.').filter(|p| !p.is_empty()).take(5) {
        node = node.get(part).unwrap_or(&Value::Null);
    }
    let Value::Array(entries) = node else { return Some("null".into()) };
    let kept: Vec<Value> = entries
        .iter()
        .map(|entry| Value::Object(fields.iter().filter_map(|f| Some(((*f).to_owned(), entry.get(*f)?.clone()))).collect()))
        .collect();
    Some(Value::Array(kept).to_string())
}

/// The real DNS and HTTPS. Called from the script's own thread, so it may block on the async runtime.
pub struct Wire;

impl Net for Wire {
    fn resolve(&self, host: &str, port: u16, timeout: Duration) -> Result<Vec<IpAddr>, String> {
        tauri::async_runtime::block_on(async {
            match tokio::time::timeout(timeout, tokio::net::lookup_host((host.to_owned(), port))).await {
                Ok(Ok(found)) => Ok(found.map(|a| a.ip()).collect()),
                Ok(Err(_)) => Err(format!("{host} could not be found.")),
                Err(_) => Err("The request timed out.".to_owned()),
            }
        })
    }

    fn send(&self, request: &Outgoing, addrs: &[IpAddr], timeout: Duration) -> Result<Incoming, String> {
        let host = request.url.host_str().unwrap_or_default();
        let port = request.url.port_or_known_default().unwrap_or(443);
        let pinned: Vec<std::net::SocketAddr> = addrs.iter().map(|ip| (*ip, port).into()).collect();
        // No proxy: a proxy resolves the name itself, past the check on the addresses.
        let client = reqwest::Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .resolve_to_addrs(host, &pinned)
            .timeout(timeout)
            .build()
            .map_err(|_| "The request could not be made.".to_owned())?;
        let mut call = if request.post { client.post(request.url.clone()) } else { client.get(request.url.clone()) };
        for (name, value) in &request.headers {
            call = call.header(name.as_str(), value.as_str());
        }
        if let Some(body) = &request.body {
            call = call.body(body.clone());
        }
        // The error's own text is not passed on: it quotes the URL, which may carry the key.
        let describe = |e: reqwest::Error| if e.is_timeout() { "The request timed out.".to_owned() } else { "The server could not be reached.".to_owned() };
        tauri::async_runtime::block_on(async {
            let mut answer = call.send().await.map_err(describe)?;
            let status = answer.status().as_u16();
            let headers = answer.headers().iter().map(|(n, v)| (n.as_str().to_owned(), String::from_utf8_lossy(v.as_bytes()).into_owned())).collect();
            if answer.content_length().is_some_and(|n| n > MAX_BODY as u64) {
                return Err("The answer is larger than 1 MB.".to_owned());
            }
            let mut body = Vec::new();
            while let Some(chunk) = answer.chunk().await.map_err(describe)? {
                body.extend_from_slice(&chunk);
                if body.len() > MAX_BODY {
                    return Err("The answer is larger than 1 MB.".to_owned());
                }
            }
            Ok(Incoming { status, headers, body })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Stub {
        dns: Vec<(&'static str, Vec<&'static str>)>,
        status: u16,
        body: String,
        sent: Arc<Mutex<Vec<(String, Vec<IpAddr>)>>>,
    }

    impl Net for Stub {
        fn resolve(&self, host: &str, _: u16, _: Duration) -> Result<Vec<IpAddr>, String> {
            match self.dns.iter().find(|(h, _)| *h == host) {
                Some((_, ips)) => Ok(ips.iter().map(|ip| ip.parse().unwrap()).collect()),
                None => Err(format!("{host} could not be found.")),
            }
        }
        fn send(&self, request: &Outgoing, addrs: &[IpAddr], _: Duration) -> Result<Incoming, String> {
            self.sent.lock().unwrap().push((request.url.to_string(), addrs.to_vec()));
            Ok(Incoming {
                status: self.status,
                headers: vec![("x-a".into(), "1".into()), ("x-a".into(), "2".into())],
                body: self.body.clone().into_bytes(),
            })
        }
    }

    fn stub() -> Stub {
        Stub { dns: vec![("api.example.com", vec!["93.184.215.14"]), ("cdn.example.net", vec!["1.1.1.1"])], status: 200, body: "{}".into(), ..Default::default() }
    }

    fn gate(net: Stub, private: bool) -> Gate<Stub> {
        Gate::new(net, "https://api.example.com/v1", &["CDN.example.net".into()], private)
    }

    fn ask(g: &Gate<Stub>, url: &str, options: Value) -> Value {
        serde_json::from_str(&g.answer(&json!({ "method": "GET", "url": url, "options": options }).to_string(), Duration::from_secs(10))).unwrap()
    }

    fn refused(g: &Gate<Stub>, url: &str) -> String {
        ask(g, url, json!({}))["error"].as_str().unwrap_or("").to_owned()
    }

    #[test]
    fn an_allowed_request_goes_to_the_address_that_was_checked() {
        let net = stub();
        let g = gate(net.clone(), false);
        let answer = ask(&g, "https://api.example.com/v1/usage", json!({}));
        assert_eq!(answer, json!({ "status": 200, "headers": { "x-a": "1, 2" }, "body": "{}" }));
        assert_eq!(*net.sent.lock().unwrap(), [("https://api.example.com/v1/usage".to_owned(), vec!["93.184.215.14".parse::<IpAddr>().unwrap()])]);
    }

    #[test]
    fn https_only() {
        let net = stub();
        let g = gate(net.clone(), true);
        for url in ["http://api.example.com/", "ftp://api.example.com/", "file:///c:/x"] {
            assert_eq!(refused(&g, url), "Only https:// addresses are allowed.", "{url}");
        }
        assert!(net.sent.lock().unwrap().is_empty());
    }

    #[test]
    fn only_the_sites_host_and_the_added_ones() {
        let net = stub();
        let g = gate(net.clone(), false);
        for url in ["https://evil.test/", "https://api.example.com.evil.test/", "https://sub.api.example.com/", "https://api.example.com@evil.test/"] {
            assert!(!refused(&g, url).is_empty(), "{url}");
        }
        assert!(net.sent.lock().unwrap().is_empty());
        assert_eq!(refused(&g, "https://cdn.example.net/"), "");
        assert_eq!(refused(&g, "https://API.EXAMPLE.COM./x"), "");
    }

    #[test]
    fn without_a_site_or_hosts_nothing_is_reachable() {
        let g = Gate::new(stub(), "", &[], true);
        assert!(refused(&g, "https://api.example.com/").contains("is not an allowed host"));
    }

    #[test]
    fn private_addresses_are_refused_by_what_the_name_resolves_to() {
        for ip in ["127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.100.1.1", "0.0.0.0", "::1", "::", "fe80::1", "fd00::1", "::ffff:127.0.0.1", "64:ff9b::a00:1", "2002:c0a8:101::1"] {
            let net = Stub { dns: vec![("api.example.com", vec![ip])], ..stub() };
            let g = gate(net.clone(), false);
            assert!(refused(&g, "https://api.example.com/").contains("on this PC or its network"), "{ip}");
            assert!(net.sent.lock().unwrap().is_empty(), "{ip}");
        }
    }

    #[test]
    fn one_private_address_among_public_ones_is_enough() {
        let g = gate(Stub { dns: vec![("api.example.com", vec!["93.184.215.14", "127.0.0.1"])], ..stub() }, false);
        assert!(refused(&g, "https://api.example.com/").contains("on this PC or its network"));
    }

    #[test]
    fn an_address_written_in_the_url_is_checked_too() {
        for site in ["https://127.0.0.1", "https://[::1]", "https://2130706433", "https://0x7f.1"] {
            let net = stub();
            let g = Gate::new(net.clone(), site, &[], false);
            assert!(refused(&g, site).contains("on this PC or its network"), "{site}");
            assert!(net.sent.lock().unwrap().is_empty(), "{site}");
        }
    }

    #[test]
    fn public_addresses_are_public() {
        for ip in ["1.1.1.1", "93.184.215.14", "8.8.8.8", "2606:4700:4700::1111", "::ffff:8.8.8.8"] {
            assert!(!is_private(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn the_opt_in_allows_local_addresses() {
        let g = gate(Stub { dns: vec![("api.example.com", vec!["127.0.0.1"])], ..stub() }, true);
        assert_eq!(refused(&g, "https://api.example.com:8443/"), "");
    }

    #[test]
    fn a_redirect_is_not_followed() {
        for status in [301, 302, 303, 307, 308] {
            let net = Stub { status, ..stub() };
            let g = gate(net.clone(), false);
            assert_eq!(refused(&g, "https://api.example.com/"), format!("The server answered with a redirect ({status}), which is not followed."));
            assert_eq!(net.sent.lock().unwrap().len(), 1);
        }
    }

    #[test]
    fn a_failing_status_is_the_scripts_to_read() {
        let g = gate(Stub { status: 429, ..stub() }, false);
        assert_eq!(ask(&g, "https://api.example.com/", json!({}))["status"], 429);
    }

    #[test]
    fn sixteen_requests_per_read_refused_ones_counted() {
        let net = stub();
        let g = gate(net.clone(), false);
        refused(&g, "https://evil.test/");
        for _ in 0..15 {
            assert_eq!(refused(&g, "https://api.example.com/"), "");
        }
        assert_eq!(refused(&g, "https://api.example.com/"), "A script may send 16 requests per read.");
        assert_eq!(net.sent.lock().unwrap().len(), 15);
    }

    #[test]
    fn bodies_over_1_mb_are_refused_both_ways() {
        let net = stub();
        let g = gate(net.clone(), false);
        let request = json!({ "method": "POST", "url": "https://api.example.com/", "options": { "body": "x".repeat(MAX_BODY + 1) } }).to_string();
        assert!(g.answer(&request, Duration::from_secs(10)).contains("The request body is larger than 1 MB."));
        assert!(net.sent.lock().unwrap().is_empty());
        let g = gate(Stub { body: "x".repeat(MAX_BODY + 1), ..stub() }, false);
        assert_eq!(refused(&g, "https://api.example.com/"), "The answer is larger than 1 MB.");
    }

    #[test]
    fn headers_a_script_may_not_set() {
        let g = gate(stub(), false);
        let with = |headers: Value| ask(&g, "https://api.example.com/", json!({ "headers": headers }))["error"].as_str().unwrap_or("").to_owned();
        assert_eq!(with(json!({ "Host": "evil.test" })), "The Host header cannot be set.");
        assert_eq!(with(json!({ "Content-Length": "4" })), "The Content-Length header cannot be set.");
        assert_eq!(with(json!({ "X-A": "1\r\nX-B: 2" })), "The X-A header must be one line.");
        assert_eq!(with(json!({ "X-A": 1 })), "The X-A header must be a string.");
        assert_eq!(with(json!({ "Authorization": "Bearer k" })), "");
    }

    #[test]
    fn no_request_starts_after_the_deadline() {
        let net = stub();
        let g = gate(net.clone(), false);
        let request = json!({ "method": "GET", "url": "https://api.example.com/", "options": {} }).to_string();
        assert!(g.answer(&request, Duration::ZERO).contains("No time is left"));
        assert!(net.sent.lock().unwrap().is_empty());
    }

    #[test]
    fn pick_keeps_the_named_fields_of_an_array() {
        let body = r#"{"data":{"items":[{"id":1,"quota":5,"noise":"x"},{"id":2,"quota":7}]}}"#;
        let g = gate(Stub { body: body.into(), ..stub() }, false);
        let answer = ask(&g, "https://api.example.com/", json!({ "pick": { "path": "data.items", "fields": ["quota"] } }));
        assert_eq!(answer["body"], r#"[{"quota":5},{"quota":7}]"#);
        let answer = ask(&g, "https://api.example.com/", json!({ "pick": { "path": "data", "fields": ["quota"] } }));
        assert_eq!(answer["body"], "null");
    }
}
