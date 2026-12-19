use reqwest::{blocking::Client, redirect::Policy, Url};
#[cfg(feature = "acceptance-test-utils")]
use std::sync::OnceLock;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    time::Duration,
};
use znet_client_core::capability::{Error, Lease, Permission, Resource};

pub const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_RESOURCE_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_STREAM_BYTES: u64 = 512 * 1024 * 1024;
const DEFAULT_CROSS_ORIGIN_USER_AGENT: &str = "ZNet-Sink/1";
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(15);
const MULTI_ADDR_FIRST_CONNECT_TIMEOUT: Duration = Duration::from_millis(1500);

/// RFC 8305 style dual-stack address interleaving: alternates IPv6 and IPv4
/// candidates while preserving relative order within each address family and
/// deduplicating identical socket addresses.
pub fn interleave_dual_stack_addrs(addrs: &[std::net::SocketAddr]) -> Vec<std::net::SocketAddr> {
    let mut v6 = Vec::new();
    let mut v4 = Vec::new();
    for &addr in addrs {
        let bucket = if addr.is_ipv6() { &mut v6 } else { &mut v4 };
        if !bucket.contains(&addr) {
            bucket.push(addr);
        }
    }
    let mut interleaved = Vec::with_capacity(v6.len() + v4.len());
    let mut i6 = v6.into_iter();
    let mut i4 = v4.into_iter();
    loop {
        let next6 = i6.next();
        let next4 = i4.next();
        if let Some(a) = next6 {
            interleaved.push(a);
        }
        if let Some(a) = next4 {
            interleaved.push(a);
        }
        if next6.is_none() && next4.is_none() {
            break;
        }
    }
    interleaved
}

fn has_any_proxy_env() -> bool {
    [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ]
    .iter()
    .any(|key| {
        std::env::var(key)
            .ok()
            .is_some_and(|v| !v.trim().is_empty())
    })
}

#[cfg(feature = "acceptance-test-utils")]
static ACCEPTANCE_ROOT_CERTIFICATE: OnceLock<Vec<u8>> = OnceLock::new();

/// Install one process-local TLS root for installed-package acceptance tests.
///
/// This API is absent from production builds. It keeps the normal configured
/// request path and certificate verification intact while allowing a test host
/// with an ephemeral certificate to exercise the complete HTTPS boundary.
#[cfg(feature = "acceptance-test-utils")]
pub fn install_acceptance_root_certificate(pem: Vec<u8>) -> Result<(), Error> {
    reqwest::Certificate::from_pem(&pem).map_err(|_| Error::InvalidRequest)?;
    ACCEPTANCE_ROOT_CERTIFICATE
        .set(pem)
        .map_err(|_| Error::InvalidRequest)
}

#[cfg(feature = "acceptance-test-utils")]
fn add_acceptance_root(
    builder: reqwest::blocking::ClientBuilder,
) -> Result<reqwest::blocking::ClientBuilder, Error> {
    let Some(pem) = ACCEPTANCE_ROOT_CERTIFICATE.get() else {
        return Ok(builder);
    };
    let certificate = reqwest::Certificate::from_pem(pem).map_err(|_| Error::InvalidRequest)?;
    Ok(builder.add_root_certificate(certificate))
}

#[cfg(not(feature = "acceptance-test-utils"))]
fn add_acceptance_root(
    builder: reqwest::blocking::ClientBuilder,
) -> Result<reqwest::blocking::ClientBuilder, Error> {
    Ok(builder)
}

#[derive(Default)]
pub struct Validators {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
    pub headers: BTreeMap<String, String>,
    /// Whether the final HTTP request that produced this response actually carried
    /// conditional validation headers (`If-None-Match` or `If-Modified-Since`).
    /// Cross-origin redirects strip those headers, so callers must only accept
    /// `304 Not Modified` when this flag is `true`.
    pub sent_conditional_headers: bool,
}

/// Target address restriction enforced on the initial URL and every redirect hop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetAddressPolicy {
    /// Allow any valid HTTP(S) target (used for explicit user-configured sources).
    #[default]
    Any,
    /// Require a publicly routable target host and IP address on every hop.
    /// Rejects loopback, private, link-local, CGNAT, ULA, unspecified, IPv4-mapped
    /// IPv6, reserved local hostnames (`localhost`, `.local`, `.internal`, etc.),
    /// and DNS rebinding to non-public IP addresses.
    PublicOnly,
    /// Require a publicly routable target host on every hop and redirect while
    /// supporting real proxy-client environments (for subscription-derived
    /// `rule-providers` and `proxy-providers`):
    /// - Every initial URL and redirect target must pass `validate_public_target_url`
    ///   (rejecting all non-public literal IPs including literal `198.18.0.0/15`,
    ///   loopback, private, link-local, metadata, ULA, single-label, and reserved
    ///   local/internal hostnames).
    /// - Direct hops (`Route::Direct`) verify DNS and pin resolved addresses,
    ///   permitting public IPs or Fake-IP TUN addresses (`198.18.0.0/15`) for
    ///   validated public domains while still blocking DNS rebinding to any
    ///   private/loopback/link-local/CGNAT/ULA/unspecified IP.
    /// - Explicit proxy hops (`Route::Proxy` / `HopRoute::GuardedProxy`) and
    ///   `Route::System` permit validated public domains so the proxy can resolve
    ///   them remotely, while still rejecting non-public/local targets before dial.
    PublicDomainsAllowProxied,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub enum Route {
    #[default]
    System,
    Direct,
    Proxy(String),
}

impl std::fmt::Debug for Route {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::System => f.write_str("Route::System"),
            Self::Direct => f.write_str("Route::Direct"),
            Self::Proxy(_) => f.write_str("Route::Proxy(\"<redacted>\")"),
        }
    }
}

pub struct StreamRequest {
    pub url: String,
    pub user_agent: String,
    pub headers: BTreeMap<String, String>,
    pub max_bytes: u64,
    pub max_redirects: usize,
    pub connect_timeout: Duration,
    pub proxy: Option<String>,
    pub no_proxy: bool,
    /// Empty means any valid HTTP(S) host. A leading dot matches subdomains.
    pub allowed_https_hosts: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct StreamHead {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub content_length: Option<u64>,
}

pub struct StreamResponse {
    pub head: StreamHead,
    pub bytes_written: u64,
}

/// Stream a bounded GET into a sink chosen after response headers are known.
/// URL validation, redirects, proxy construction, deadline checks and byte
/// accounting stay inside the shared executor. Native cache code only decides
/// whether a successful response replaces or appends its local partial file.
pub fn stream_get(
    lease: &Lease,
    input: &StreamRequest,
    mut sink: impl FnMut(&StreamHead) -> std::io::Result<Option<Box<dyn Write>>>,
    mut progress: impl FnMut(u64),
) -> Result<Resource<StreamResponse>, Error> {
    if input.max_bytes == 0
        || input.max_bytes > MAX_STREAM_BYTES
        || input.max_redirects > 10
        || input.connect_timeout.is_zero()
        || input.connect_timeout > Duration::from_secs(60)
    {
        return Err(Error::BudgetExceeded);
    }
    let mut url = parse(&input.url)?;
    check_stream_host(&url, &input.allowed_https_hosts)?;
    let permission = Permission::new("network.download", url.origin().ascii_serialization());
    lease.execute(&permission, || {
        let mut request_headers = checked_headers(&input.headers)?;
        let mut builder = Client::builder()
            .redirect(Policy::none())
            .user_agent(&input.user_agent)
            .connect_timeout(input.connect_timeout);
        if input.no_proxy {
            builder = builder.no_proxy();
        } else if let Some(proxy) = &input.proxy {
            builder = builder.proxy(reqwest::Proxy::all(proxy).map_err(|_| Error::InvalidRequest)?);
        }
        let client = builder.build().map_err(|_| Error::InvalidRequest)?;
        for hop in 0..=input.max_redirects {
            lease.check(Some(&Permission::new(
                "network.download",
                url.origin().ascii_serialization(),
            )))?;
            let response = client
                .get(url.clone())
                .headers(request_headers.clone())
                .timeout(lease.remaining()?)
                .send()
                .map_err(|_| Error::Transport)?;
            lease.check(None)?;
            if matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
                if hop == input.max_redirects {
                    return Err(Error::BudgetExceeded);
                }
                let location = response
                    .headers()
                    .get("location")
                    .and_then(|value| value.to_str().ok())
                    .ok_or(Error::InvalidRequest)?;
                let next = parse(
                    url.join(location)
                        .map_err(|_| Error::InvalidRequest)?
                        .as_str(),
                )?;
                if url.scheme() == "https" && next.scheme() != "https" {
                    return Err(Error::PermissionDenied);
                }
                check_stream_host(&next, &input.allowed_https_hosts)?;
                if next.origin() != url.origin() {
                    for name in ["authorization", "cookie", "proxy-authorization"] {
                        request_headers.remove(name);
                    }
                }
                url = next;
                continue;
            }
            let head = StreamHead {
                status: response.status().as_u16(),
                content_length: response.content_length(),
                headers: selected_headers(
                    response.headers(),
                    &["content-encoding", "content-range", "etag", "retry-after"],
                ),
            };
            let Some(mut output) = sink(&head).map_err(|_| Error::Transport)? else {
                return Ok((
                    StreamResponse {
                        head,
                        bytes_written: 0,
                    },
                    0,
                ));
            };
            if head
                .content_length
                .is_some_and(|size| size > input.max_bytes)
            {
                return Err(Error::BudgetExceeded);
            }
            let mut response = response;
            let mut bytes = 0_u64;
            let mut chunk = [0_u8; 64 * 1024];
            loop {
                lease.check(None)?;
                let count = response.read(&mut chunk).map_err(|_| Error::Transport)?;
                if count == 0 {
                    break;
                }
                bytes = bytes.saturating_add(count as u64);
                if bytes > input.max_bytes {
                    return Err(Error::BudgetExceeded);
                }
                output
                    .write_all(&chunk[..count])
                    .map_err(|_| Error::Transport)?;
                progress(bytes);
            }
            output.flush().map_err(|_| Error::Transport)?;
            if head.content_length.is_some_and(|size| size != bytes) {
                return Err(Error::Transport);
            }
            return Ok((
                StreamResponse {
                    head,
                    bytes_written: bytes,
                },
                usize::try_from(bytes).map_err(|_| Error::BudgetExceeded)?,
            ));
        }
        Err(Error::BudgetExceeded)
    })
}

pub fn is_https_host_url(url: &str, host: &str) -> bool {
    parse(url).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str() == Some(host)
            && url.port().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
    })
}

fn check_stream_host(url: &Url, allowed: &[String]) -> Result<(), Error> {
    if allowed.is_empty() {
        return Ok(());
    }
    let host = url.host_str().ok_or(Error::InvalidRequest)?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !allowed.iter().any(|entry| {
            entry.strip_prefix('.').map_or(host == entry, |suffix| {
                host.ends_with(&format!(".{suffix}"))
            })
        })
    {
        return Err(Error::PermissionDenied);
    }
    Ok(())
}

fn checked_headers(
    headers: &BTreeMap<String, String>,
) -> Result<reqwest::header::HeaderMap, Error> {
    if headers.len() > 24
        || headers
            .iter()
            .map(|(name, value)| name.len() + value.len())
            .sum::<usize>()
            > 16 * 1024
    {
        return Err(Error::BudgetExceeded);
    }
    let mut result = reqwest::header::HeaderMap::new();
    for (name, value) in headers {
        let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| Error::InvalidRequest)?;
        if matches!(
            name.as_str(),
            "host"
                | "content-length"
                | "connection"
                | "transfer-encoding"
                | "proxy-connection"
                | "upgrade"
                | "te"
                | "trailer"
        ) {
            return Err(Error::PermissionDenied);
        }
        result.insert(
            name,
            reqwest::header::HeaderValue::from_str(value).map_err(|_| Error::InvalidRequest)?,
        );
    }
    Ok(result)
}

fn selected_headers(
    headers: &reqwest::header::HeaderMap,
    names: &[&str],
) -> BTreeMap<String, String> {
    names
        .iter()
        .filter_map(|name| {
            headers
                .get(*name)
                .and_then(|value| value.to_str().ok())
                .map(|value| ((*name).to_owned(), value.to_owned()))
        })
        .collect()
}
/// Canonical scope at the service boundary. Reject implicit URL credentials.
pub fn origin(url: &str) -> Result<String, Error> {
    let url = parse(url)?;
    Ok(url.origin().ascii_serialization())
}
fn parse(url: &str) -> Result<Url, Error> {
    if url.len() > 8192 {
        return Err(Error::InvalidRequest);
    }
    let url = Url::parse(url).map_err(|_| Error::InvalidRequest)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Error::InvalidRequest);
    }
    Ok(url)
}

pub fn is_public_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => is_public_ipv4(v4),
        std::net::IpAddr::V6(v6) => is_public_ipv6(v6),
    }
}

fn is_fake_ip_tun_v4(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 198 && (o[1] & 0xfe) == 18
        }
        std::net::IpAddr::V6(_) => false,
    }
}

fn is_public_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let o = ip.octets();
    !(o[0] == 0 // 0.0.0.0/8 ("This network", includes 0.0.0.0)
        || o[0] == 10 // 10.0.0.0/8 private
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // 100.64.0.0/10 CGNAT / shared
        || o[0] == 127 // 127.0.0.0/8 loopback
        || (o[0] == 169 && o[1] == 254) // 169.254.0.0/16 link-local
        || (o[0] == 172 && (o[1] & 0xf0) == 16) // 172.16.0.0/12 private
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24 IETF protocol assignments
        || (o[0] == 192 && o[1] == 0 && o[2] == 2) // 192.0.2.0/24 TEST-NET-1
        || (o[0] == 192 && o[1] == 168) // 192.168.0.0/16 private
        || (o[0] == 198 && (o[1] & 0xfe) == 18) // 198.18.0.0/15 benchmarking
        || (o[0] == 198 && o[1] == 51 && o[2] == 100) // 198.51.100.0/24 TEST-NET-2
        || (o[0] == 203 && o[1] == 0 && o[2] == 113) // 203.0.113.0/24 TEST-NET-3
        || o[0] >= 224) // 224.0.0.0/4 multicast, 240.0.0.0/4 reserved, 255.255.255.255 broadcast
}

fn is_public_ipv6(ip: std::net::Ipv6Addr) -> bool {
    if ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() || ip.to_ipv4_mapped().is_some()
    {
        return false;
    }
    let s = ip.segments();
    // ULA fc00::/7
    if (s[0] & 0xfe00) == 0xfc00 {
        return false;
    }
    // Link-local fe80::/10 and deprecated site-local fec0::/10
    if (s[0] & 0xffc0) == 0xfe80 || (s[0] & 0xffc0) == 0xfec0 {
        return false;
    }
    // Only global unicast 2000::/3 is publicly routable (rejects ::/96, 100::/64, 64:ff9b::/96, etc.).
    if (s[0] & 0xe000) != 0x2000 {
        return false;
    }
    // Reject documentation 2001:db8::/32, Teredo 2001::/32, benchmarking 2001:2::/48, Orchid 2001:10::/28 & 2001:20::/28.
    if s[0] == 0x2001
        && (s[1] == 0x0db8
            || s[1] == 0x0000
            || (s[1] == 0x0002 && s[2] == 0x0000)
            || (s[1] & 0xfff0) == 0x0010
            || (s[1] & 0xfff0) == 0x0020)
    {
        return false;
    }
    // 6to4 (2002::/16) embeds an IPv4 address in segments 1..=2.
    if s[0] == 0x2002 {
        let embedded =
            std::net::Ipv4Addr::new((s[1] >> 8) as u8, s[1] as u8, (s[2] >> 8) as u8, s[2] as u8);
        return is_public_ipv4(embedded);
    }
    true
}

fn normalized_url_host(url: &Url) -> Result<String, Error> {
    let raw = url.host_str().ok_or(Error::InvalidRequest)?;
    let stripped = raw
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(raw.trim());
    if stripped.is_empty() {
        return Err(Error::InvalidRequest);
    }
    Ok(stripped.to_string())
}

fn validate_public_target_url(url: &Url) -> Result<(), Error> {
    let host = normalized_url_host(url)?;
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return if is_public_ip(ip) {
            Ok(())
        } else {
            Err(Error::PermissionDenied)
        };
    }
    let normalized = host.trim_end_matches('.').to_ascii_lowercase();
    if normalized.is_empty()
        || !normalized.contains('.')
        || normalized == "localhost"
        || normalized.ends_with(".localhost")
        || normalized == "local"
        || normalized.ends_with(".local")
        || normalized == "internal"
        || normalized.ends_with(".internal")
        || normalized == "localdomain"
        || normalized.ends_with(".localdomain")
        || normalized == "home.arpa"
        || normalized.ends_with(".home.arpa")
    {
        return Err(Error::PermissionDenied);
    }
    if let Ok(ip) = normalized.parse::<std::net::IpAddr>() {
        if !is_public_ip(ip) {
            return Err(Error::PermissionDenied);
        }
    }
    Ok(())
}

#[cfg(test)]
type TestDnsResolver =
    std::sync::Arc<dyn Fn(&str, u16) -> std::io::Result<Vec<std::net::SocketAddr>> + Send + Sync>;

#[cfg(test)]
thread_local! {
    static TEST_DNS_RESOLVER: std::cell::RefCell<Option<TestDnsResolver>> =
        const { std::cell::RefCell::new(None) };
}

fn resolve_host_addrs(host: &str, port: u16) -> std::io::Result<Vec<std::net::SocketAddr>> {
    #[cfg(test)]
    if let Some(resolver) = TEST_DNS_RESOLVER.with(|slot| slot.borrow().clone()) {
        return resolver(host, port);
    }
    std::net::ToSocketAddrs::to_socket_addrs(&(host, port)).map(|iter| iter.collect())
}

/// Validate a hop target for direct/system connections under public-target policies.
/// Returns `Some((domain, verified_addrs))` when DNS pinning must be applied to the
/// HTTP client to prevent DNS rebinding between validation and TCP connect.
fn verify_and_pin_direct_public_target(
    url: &Url,
    allow_fake_ip_tun: bool,
    transport_failure: &mut Option<TransportFailure>,
) -> Result<Option<(String, Vec<std::net::SocketAddr>)>, Error> {
    validate_public_target_url(url)?;
    let host = normalized_url_host(url)?;
    if host.parse::<std::net::IpAddr>().is_ok() {
        return Ok(None);
    }
    let port = url.port_or_known_default().ok_or(Error::InvalidRequest)?;
    let addrs = resolve_host_addrs(&host, port).map_err(|_| {
        *transport_failure = Some(TransportFailure::Connect);
        Error::Transport
    })?;
    if addrs.is_empty() {
        *transport_failure = Some(TransportFailure::Connect);
        return Err(Error::Transport);
    }
    let all_allowed = addrs
        .iter()
        .all(|addr| is_public_ip(addr.ip()) || (allow_fake_ip_tun && is_fake_ip_tun_v4(addr.ip())));
    if !all_allowed {
        return Err(Error::PermissionDenied);
    }
    Ok(Some((host, interleave_dual_stack_addrs(&addrs))))
}

fn resolve_interleaved_direct_addrs_any(
    url: &Url,
    hop_route: &Route,
) -> Option<(String, Vec<std::net::SocketAddr>)> {
    match hop_route {
        Route::Direct => {}
        Route::System if !has_any_proxy_env() => {}
        _ => return None,
    }
    let host = normalized_url_host(url).ok()?;
    if host.parse::<std::net::IpAddr>().is_ok() {
        return None;
    }
    let port = url.port_or_known_default()?;
    let addrs = resolve_host_addrs(&host, port).ok()?;
    if addrs.len() <= 1 {
        return None;
    }
    let interleaved = interleave_dual_stack_addrs(&addrs);
    (interleaved.len() > 1).then_some((host, interleaved))
}

/// Validate a hop target for proxy-routed requests under `TargetAddressPolicy::PublicOnly`.
/// Proxies perform their own DNS resolution for domain targets, which prevents the client
/// from verifying or pinning the final dialed IP address. Fail closed on any domain target
/// and only permit statically verified literal public IPv4/IPv6 addresses over proxy routes.
fn verify_proxied_public_target(url: &Url) -> Result<(), Error> {
    validate_public_target_url(url)?;
    let host = normalized_url_host(url)?;
    match host.parse::<std::net::IpAddr>() {
        Ok(ip) if is_public_ip(ip) => Ok(()),
        _ => Err(Error::PermissionDenied),
    }
}
/// The only HTTP executor for migrated callers. Every redirect is checked before
/// sending; transport time is bounded by the shared lease. No URLs/body in errors.
pub fn get(
    lease: &Lease,
    url: &str,
    user_agent: &str,
    max_bytes: usize,
    response_headers: &[&str],
) -> Result<Resource<Response>, Error> {
    get_conditional(
        lease,
        url,
        user_agent,
        max_bytes,
        response_headers,
        &Validators::default(),
    )
}

pub fn get_conditional(
    lease: &Lease,
    url: &str,
    user_agent: &str,
    max_bytes: usize,
    response_headers: &[&str],
    validators: &Validators,
) -> Result<Resource<Response>, Error> {
    get_conditional_with_route(
        lease,
        url,
        user_agent,
        max_bytes,
        response_headers,
        validators,
        Route::System,
    )
}

pub fn get_conditional_with_route(
    lease: &Lease,
    url: &str,
    user_agent: &str,
    max_bytes: usize,
    response_headers: &[&str],
    validators: &Validators,
    route: Route,
) -> Result<Resource<Response>, Error> {
    get_conditional_in_batch_with_route(
        lease,
        url,
        user_agent,
        max_bytes,
        response_headers,
        validators,
        route,
        None,
    )
}

/// One sync pass can share the transport while every resource retains its own lease.
/// Cached clients are keyed by `(user_agent, route)` so mismatched routes never reuse a client.
#[derive(Default)]
pub struct ConditionalGetBatch {
    clients: std::sync::Mutex<Vec<(String, Route, Client)>>,
    remaining: Option<std::sync::atomic::AtomicUsize>,
    limited: std::sync::atomic::AtomicBool,
}

impl ConditionalGetBatch {
    pub fn bounded(bytes: usize) -> Self {
        Self {
            remaining: Some(std::sync::atomic::AtomicUsize::new(bytes)),
            ..Self::default()
        }
    }

    pub fn rate_limited(&self) -> bool {
        self.limited.load(std::sync::atomic::Ordering::Acquire)
    }

    fn check_start(&self, lease: &Lease) -> Result<(), Error> {
        if let Some(left) = &self.remaining {
            lease.check(None)?;
            if left.load(std::sync::atomic::Ordering::Acquire) == 0 {
                return Err(Error::BudgetExceeded);
            }
        }
        Ok(())
    }

    // Resource::take releases the lease's live resource charge. A negotiation
    // also needs a cumulative limit, even for failed and discarded bodies.
    fn debit(&self, bytes: usize) -> Result<(), Error> {
        use std::sync::atomic::Ordering;
        if let Some(left) = &self.remaining {
            left.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                n.checked_sub(bytes)
            })
            .map_err(|_| Error::BudgetExceeded)?;
        }
        Ok(())
    }

    fn get_cached(&self, user_agent: &str, route: &Route) -> Option<Client> {
        self.clients
            .lock()
            .ok()?
            .iter()
            .find(|(ua, cached_route, _)| ua == user_agent && cached_route == route)
            .map(|(_, _, client)| client.clone())
    }

    fn insert_cached(&self, user_agent: &str, route: &Route, client: &Client) {
        let Ok(mut entries) = self.clients.lock() else {
            return;
        };
        if entries
            .iter()
            .any(|(ua, cached_route, _)| ua == user_agent && cached_route == route)
        {
            return;
        }
        if entries.len() < 8 {
            entries.push((user_agent.to_owned(), route.clone(), client.clone()));
        }
    }
}

/// Outcome error for `get_conditional_in_batch_with_route_resolver` so caller-supplied
/// per-hop route/ownership errors propagate without being collapsed into a generic transport error.
#[derive(Debug)]
pub enum RouteResolveError<E> {
    Capability(Error),
    Route(E),
}

/// Opaque RAII lease returned by `DialAcquire` and held strictly across the
/// `TcpStream::connect_timeout` syscall to synchronize dialing with managed-proxy invalidation.
pub type DialLease = Box<dyn Send>;

/// Callback invoked at the exact TCP dial layer immediately before connecting to a
/// managed local proxy. Returning `Err(e)` aborts before `TcpStream::connect_timeout`.
pub type DialAcquire<E> = std::sync::Arc<dyn Fn() -> Result<DialLease, E> + Send + Sync>;

/// Callback verified after receiving response headers and body so mid-flight unexpected
/// runtime crashes are still surfaced cleanly.
pub type DialVerify<E> = std::sync::Arc<dyn Fn() -> Result<(), E> + Send + Sync>;

/// Per-hop routing decision returned by `get_conditional_in_batch_with_route_resolver`.
pub enum HopRoute<E> {
    /// Static system, direct, or unguarded explicit proxy route.
    Static(Route),
    /// Managed local HTTP proxy dialed through an in-process single-hop loopback bridge
    /// that holds `acquire_dial_lease()` strictly across `TcpStream::connect_timeout`.
    GuardedProxy {
        host: String,
        port: u16,
        acquire_dial_lease: DialAcquire<E>,
        verify_after_transfer: DialVerify<E>,
    },
}

impl<E> std::fmt::Debug for HopRoute<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Static(route) => f.debug_tuple("Static").field(route).finish(),
            Self::GuardedProxy { host, port, .. } => f
                .debug_struct("GuardedProxy")
                .field("host", host)
                .field("port", port)
                .finish_non_exhaustive(),
        }
    }
}

impl<E> From<Route> for HopRoute<E> {
    fn from(route: Route) -> Self {
        Self::Static(route)
    }
}

fn connect_guarded_upstream(
    host: &str,
    port: u16,
    timeout: Duration,
) -> std::io::Result<std::net::TcpStream> {
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return std::net::TcpStream::connect_timeout(&std::net::SocketAddr::new(ip, port), timeout);
    }
    let addrs: Vec<std::net::SocketAddr> =
        std::net::ToSocketAddrs::to_socket_addrs(&(host, port))?.collect();
    let mut last_error = None;
    for addr in addrs {
        match std::net::TcpStream::connect_timeout(&addr, timeout) {
            Ok(stream) => return Ok(stream),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            "guarded proxy host resolved to no addresses",
        )
    }))
}

struct GuardedDialBridge<E> {
    bridge_addr: std::net::SocketAddr,
    shutdown: std::sync::Arc<std::sync::atomic::AtomicBool>,
    accepted: std::sync::Arc<std::sync::atomic::AtomicBool>,
    active_streams: std::sync::Arc<
        std::sync::Mutex<(Option<std::net::TcpStream>, Option<std::net::TcpStream>)>,
    >,
    dial_rejected: std::sync::Arc<std::sync::Mutex<Option<E>>>,
    verify_after_transfer: DialVerify<E>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl<E: Send + Sync + 'static> GuardedDialBridge<E> {
    fn start(
        host: String,
        port: u16,
        acquire_dial_lease: DialAcquire<E>,
        verify_after_transfer: DialVerify<E>,
    ) -> Result<Self, Error> {
        use std::net::{Shutdown, TcpListener};
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        };

        let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| Error::Transport)?;
        let bridge_addr = listener.local_addr().map_err(|_| Error::Transport)?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let accepted = Arc::new(AtomicBool::new(false));
        let active_streams = Arc::new(Mutex::new((None, None)));
        let dial_rejected = Arc::new(Mutex::new(None));

        let worker_shutdown = shutdown.clone();
        let worker_accepted = accepted.clone();
        let worker_streams = active_streams.clone();
        let worker_rejected = dial_rejected.clone();

        let worker = std::thread::spawn(move || {
            let Ok((client_stream, _)) = listener.accept() else {
                return;
            };
            worker_accepted.store(true, Ordering::SeqCst);
            drop(listener);
            if worker_shutdown.load(Ordering::SeqCst) {
                return;
            }

            // Acquire the synchronized dial lease right at the TCP dial layer.
            // If invalidation/stop already began, abort with ZERO upstream TcpStream::connect.
            let dial_lease = match (acquire_dial_lease)() {
                Ok(lease) => lease,
                Err(err) => {
                    if let Ok(mut slot) = worker_rejected.lock() {
                        *slot = Some(err);
                    }
                    let _ = client_stream.shutdown(Shutdown::Both);
                    return;
                }
            };
            // TcpStream::connect_timeout executes STRICTLY while holding `dial_lease`.
            let upstream_result = connect_guarded_upstream(&host, port, Duration::from_secs(2));
            // Release `dial_lease` immediately once connect finishes (< 1 ms on loopback).
            drop(dial_lease);

            let Ok(upstream_stream) = upstream_result else {
                let _ = client_stream.shutdown(Shutdown::Both);
                return;
            };

            let _ = client_stream.set_nodelay(true);
            let _ = upstream_stream.set_nodelay(true);
            if let Ok(mut streams) = worker_streams.lock() {
                streams.0 = client_stream.try_clone().ok();
                streams.1 = upstream_stream.try_clone().ok();
            }
            if worker_shutdown.load(Ordering::SeqCst) {
                let _ = client_stream.shutdown(Shutdown::Both);
                let _ = upstream_stream.shutdown(Shutdown::Both);
                return;
            }

            let Ok(mut client_read) = client_stream.try_clone() else {
                return;
            };
            let Ok(mut upstream_write) = upstream_stream.try_clone() else {
                return;
            };
            let mut upstream_read = upstream_stream;
            let mut client_write = client_stream;

            let c2u = std::thread::spawn(move || {
                let _ = std::io::copy(&mut client_read, &mut upstream_write);
                let _ = upstream_write.shutdown(Shutdown::Both);
            });
            let _ = std::io::copy(&mut upstream_read, &mut client_write);
            let _ = client_write.shutdown(Shutdown::Write);
            let _ = c2u.join();
        });

        Ok(Self {
            bridge_addr,
            shutdown,
            accepted,
            active_streams,
            dial_rejected,
            verify_after_transfer,
            worker: Some(worker),
        })
    }

    fn proxy_url(&self) -> String {
        format!("http://{}", self.bridge_addr)
    }

    fn finish(&mut self) {
        use std::net::{Shutdown, TcpStream};
        use std::sync::atomic::Ordering;

        self.shutdown.store(true, Ordering::SeqCst);
        if let Ok(mut streams) = self.active_streams.lock() {
            if let Some(stream) = streams.0.take() {
                let _ = stream.shutdown(Shutdown::Both);
            }
            if let Some(stream) = streams.1.take() {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
        if !self.accepted.load(Ordering::SeqCst) {
            let _ = TcpStream::connect_timeout(&self.bridge_addr, Duration::from_millis(200));
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }

    fn take_dial_rejected(&mut self) -> Option<E> {
        self.finish();
        self.dial_rejected
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
    }

    fn verify_after_transfer(&self) -> Result<(), E> {
        (self.verify_after_transfer)()
    }
}

impl<E> Drop for GuardedDialBridge<E> {
    fn drop(&mut self) {
        use std::net::{Shutdown, TcpStream};
        use std::sync::atomic::Ordering;

        self.shutdown.store(true, Ordering::SeqCst);
        if let Ok(mut streams) = self.active_streams.lock() {
            if let Some(stream) = streams.0.take() {
                let _ = stream.shutdown(Shutdown::Both);
            }
            if let Some(stream) = streams.1.take() {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
        if !self.accepted.load(Ordering::SeqCst) {
            let _ = TcpStream::connect_timeout(&self.bridge_addr, Duration::from_millis(200));
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

pub fn get_conditional_in_batch(
    lease: &Lease,
    url: &str,
    user_agent: &str,
    max_bytes: usize,
    response_headers: &[&str],
    validators: &Validators,
    batch: Option<&ConditionalGetBatch>,
) -> Result<Resource<Response>, Error> {
    get_conditional_in_batch_with_route(
        lease,
        url,
        user_agent,
        max_bytes,
        response_headers,
        validators,
        Route::System,
        batch,
    )
}

pub fn get_conditional_in_batch_with_policy(
    lease: &Lease,
    url: &str,
    user_agent: &str,
    max_bytes: usize,
    response_headers: &[&str],
    validators: &Validators,
    target_policy: TargetAddressPolicy,
    batch: Option<&ConditionalGetBatch>,
) -> Result<Resource<Response>, Error> {
    get_conditional_in_batch_with_route_and_policy(
        lease,
        url,
        user_agent,
        max_bytes,
        response_headers,
        validators,
        Route::System,
        target_policy,
        batch,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn get_conditional_in_batch_with_route(
    lease: &Lease,
    url: &str,
    user_agent: &str,
    max_bytes: usize,
    response_headers: &[&str],
    validators: &Validators,
    route: Route,
    batch: Option<&ConditionalGetBatch>,
) -> Result<Resource<Response>, Error> {
    get_conditional_in_batch_with_route_and_policy(
        lease,
        url,
        user_agent,
        max_bytes,
        response_headers,
        validators,
        route,
        TargetAddressPolicy::Any,
        batch,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn get_conditional_in_batch_with_route_and_policy(
    lease: &Lease,
    url: &str,
    user_agent: &str,
    max_bytes: usize,
    response_headers: &[&str],
    validators: &Validators,
    route: Route,
    target_policy: TargetAddressPolicy,
    batch: Option<&ConditionalGetBatch>,
) -> Result<Resource<Response>, Error> {
    let mut headers = BTreeMap::new();
    if let Some(value) = &validators.etag {
        headers.insert("if-none-match".into(), value.clone());
    }
    if let Some(value) = &validators.last_modified {
        headers.insert("if-modified-since".into(), value.clone());
    }
    exchange(
        lease,
        &Request {
            method: "GET".into(),
            url: url.into(),
            headers,
            body: Vec::new(),
        },
        Options {
            batch,
            capability: "network.get",
            permission_scope: None,
            user_agent,
            max_bytes,
            response_headers,
            follow: true,
            route,
            target_policy,
        },
    )
}

/// Strict allowlist of optional subscription metadata headers that callers may
/// attach when `send_device_id` is explicitly enabled. Any other header name is
/// rejected at the capability boundary with `Error::PermissionDenied`.
pub const ALLOWED_SUBSCRIPTION_EXTRA_HEADERS: &[&str] =
    &["x-hwid", "x-device-os", "x-ver-os", "x-device-model"];

/// Conditional GET that resolves and verifies the concrete network route right before
/// EVERY HTTP send — both the initial target URL and every manual redirect hop.
#[allow(clippy::too_many_arguments)]
pub fn get_conditional_in_batch_with_route_resolver<E, F>(
    lease: &Lease,
    url: &str,
    user_agent: &str,
    max_bytes: usize,
    response_headers: &[&str],
    validators: &Validators,
    batch: Option<&ConditionalGetBatch>,
    resolve_route: F,
) -> Result<Resource<Response>, RouteResolveError<E>>
where
    E: Send + Sync + 'static,
    F: FnMut(&str) -> Result<HopRoute<E>, E>,
{
    get_conditional_in_batch_with_route_resolver_and_headers(
        lease,
        url,
        user_agent,
        max_bytes,
        response_headers,
        validators,
        &BTreeMap::new(),
        batch,
        resolve_route,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn get_conditional_in_batch_with_route_resolver_and_policy<E, F>(
    lease: &Lease,
    url: &str,
    user_agent: &str,
    max_bytes: usize,
    response_headers: &[&str],
    validators: &Validators,
    target_policy: TargetAddressPolicy,
    batch: Option<&ConditionalGetBatch>,
    resolve_route: F,
) -> Result<Resource<Response>, RouteResolveError<E>>
where
    E: Send + Sync + 'static,
    F: FnMut(&str) -> Result<HopRoute<E>, E>,
{
    get_conditional_in_batch_with_route_resolver_headers_and_policy(
        lease,
        url,
        user_agent,
        max_bytes,
        response_headers,
        validators,
        &BTreeMap::new(),
        target_policy,
        batch,
        resolve_route,
    )
}

/// Conditional GET with per-hop route resolution plus strictly allowlisted
/// subscription metadata headers (`x-hwid`, `x-device-os`, `x-ver-os`,
/// `x-device-model`). All SSRF, size, redirect, lease, and cross-origin header
/// stripping invariants remain identical to `get_conditional_in_batch_with_route_resolver`.
#[allow(clippy::too_many_arguments)]
pub fn get_conditional_in_batch_with_route_resolver_and_headers<E, F>(
    lease: &Lease,
    url: &str,
    user_agent: &str,
    max_bytes: usize,
    response_headers: &[&str],
    validators: &Validators,
    extra_headers: &BTreeMap<String, String>,
    batch: Option<&ConditionalGetBatch>,
    resolve_route: F,
) -> Result<Resource<Response>, RouteResolveError<E>>
where
    E: Send + Sync + 'static,
    F: FnMut(&str) -> Result<HopRoute<E>, E>,
{
    get_conditional_in_batch_with_route_resolver_headers_and_policy(
        lease,
        url,
        user_agent,
        max_bytes,
        response_headers,
        validators,
        extra_headers,
        TargetAddressPolicy::Any,
        batch,
        resolve_route,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn get_conditional_in_batch_with_route_resolver_headers_and_policy<E, F>(
    lease: &Lease,
    url: &str,
    user_agent: &str,
    max_bytes: usize,
    response_headers: &[&str],
    validators: &Validators,
    extra_headers: &BTreeMap<String, String>,
    target_policy: TargetAddressPolicy,
    batch: Option<&ConditionalGetBatch>,
    resolve_route: F,
) -> Result<Resource<Response>, RouteResolveError<E>>
where
    E: Send + Sync + 'static,
    F: FnMut(&str) -> Result<HopRoute<E>, E>,
{
    get_conditional_diagnosed(
        lease,
        url,
        user_agent,
        max_bytes,
        response_headers,
        validators,
        extra_headers,
        target_policy,
        batch,
        &mut None,
        resolve_route,
    )
}

/// Same conditional exchange. A route or final lease error supersedes transport.
#[allow(clippy::too_many_arguments)]
pub fn get_conditional_diagnosed<E, F>(
    lease: &Lease,
    url: &str,
    user_agent: &str,
    max_bytes: usize,
    response_headers: &[&str],
    validators: &Validators,
    extra_headers: &BTreeMap<String, String>,
    target_policy: TargetAddressPolicy,
    batch: Option<&ConditionalGetBatch>,
    transport: &mut Option<TransportFailure>,
    mut resolve_route: F,
) -> Result<Resource<Response>, RouteResolveError<E>>
where
    E: Send + Sync + 'static,
    F: FnMut(&str) -> Result<HopRoute<E>, E>,
{
    *transport = None;
    let mut headers = BTreeMap::new();
    if let Some(value) = &validators.etag {
        headers.insert("if-none-match".into(), value.clone());
    }
    if let Some(value) = &validators.last_modified {
        headers.insert("if-modified-since".into(), value.clone());
    }
    for (raw_name, value) in extra_headers {
        let normalized = raw_name.trim().to_ascii_lowercase();
        if !ALLOWED_SUBSCRIPTION_EXTRA_HEADERS.contains(&normalized.as_str()) {
            return Err(RouteResolveError::Capability(Error::PermissionDenied));
        }
        if value.is_empty()
            || value.len() > 256
            || !value.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
        {
            return Err(RouteResolveError::Capability(Error::InvalidRequest));
        }
        if headers.contains_key(&normalized) {
            return Err(RouteResolveError::Capability(Error::InvalidRequest));
        }
        headers.insert(normalized, value.clone());
    }
    let mut route_error: Option<E> = None;
    let mut observed = None;
    let result = exchange_diagnosed_with_hop_resolver(
        lease,
        &Request {
            method: "GET".into(),
            url: url.into(),
            headers,
            body: Vec::new(),
        },
        Options {
            batch,
            capability: "network.get",
            permission_scope: None,
            user_agent,
            max_bytes,
            response_headers,
            follow: true,
            route: Route::System,
            target_policy,
        },
        None,
        &mut observed,
        Some(&mut resolve_route),
        &mut route_error,
    );
    match result {
        Ok(resource) => Ok(resource),
        Err(Error::Transport) => match route_error {
            Some(error) => Err(RouteResolveError::Route(error)),
            None => {
                *transport = observed;
                Err(RouteResolveError::Capability(Error::Transport))
            }
        },
        Err(error) => Err(RouteResolveError::Capability(error)),
    }
}

/// General HTTP request. Redirect responses are returned to the caller so a
/// credential/body can never be forwarded automatically to another origin.
pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}
pub fn request(
    lease: &Lease,
    request: &Request,
    max_bytes: usize,
) -> Result<Resource<Response>, Error> {
    exchange(
        lease,
        request,
        Options {
            batch: None,
            capability: "network.request",
            permission_scope: None,
            user_agent: "ZNet-Sink-Plugin/1",
            max_bytes,
            response_headers: &["content-type", "location"],
            follow: false,
            route: Route::System,
            target_policy: TargetAddressPolicy::Any,
        },
    )
}

/// Request an exact HTTPS origin selected through a declared configuration
/// field. The permission scope is the field id rather than a mutable URL; the
/// host must supply the already-validated current origin.
pub fn configured_request(
    lease: &Lease,
    request: &Request,
    configuration_scope: &str,
    allowed_origin: &str,
    route: Route,
    max_bytes: usize,
) -> Result<Resource<Response>, Error> {
    let request_origin = origin(&request.url)?;
    let allowed = parse(allowed_origin)?;
    if allowed.scheme() != "https"
        || allowed.path() != "/"
        || allowed.query().is_some()
        || allowed.fragment().is_some()
        || request_origin != allowed.origin().ascii_serialization()
    {
        return Err(Error::PermissionDenied);
    }
    exchange(
        lease,
        request,
        Options {
            batch: None,
            capability: "network.configured.request",
            permission_scope: Some(configuration_scope),
            user_agent: "ZNet-Sink-Plugin/1",
            max_bytes,
            response_headers: &["content-type", "location"],
            follow: false,
            route,
            target_policy: TargetAddressPolicy::Any,
        },
    )
}
struct Options<'a> {
    batch: Option<&'a ConditionalGetBatch>,
    capability: &'a str,
    permission_scope: Option<&'a str>,
    user_agent: &'a str,
    max_bytes: usize,
    response_headers: &'a [&'a str],
    follow: bool,
    route: Route,
    target_policy: TargetAddressPolicy,
}
mod diagnostics;
pub use diagnostics::{get_with_diagnostics, ConnectStage, RequestFailure, TransportFailure};

fn exchange(
    lease: &Lease,
    input: &Request,
    options: Options<'_>,
) -> Result<Resource<Response>, Error> {
    exchange_diagnosed(lease, input, options, None, &mut None)
}

fn exchange_diagnosed(
    lease: &Lease,
    input: &Request,
    options: Options<'_>,
    timeout: Option<std::time::Duration>,
    transport_failure: &mut Option<TransportFailure>,
) -> Result<Resource<Response>, Error> {
    let mut unused_route_error: Option<()> = None;
    exchange_diagnosed_with_hop_resolver::<()>(
        lease,
        input,
        options,
        timeout,
        transport_failure,
        None,
        &mut unused_route_error,
    )
}

type HopRouteResolver<'a, E> = &'a mut dyn FnMut(&str) -> Result<HopRoute<E>, E>;

fn exchange_diagnosed_with_hop_resolver<E: Send + Sync + 'static>(
    lease: &Lease,
    input: &Request,
    options: Options<'_>,
    timeout: Option<std::time::Duration>,
    transport_failure: &mut Option<TransportFailure>,
    mut hop_resolver: Option<HopRouteResolver<'_, E>>,
    route_error: &mut Option<E>,
) -> Result<Resource<Response>, Error> {
    let Options {
        batch,
        capability,
        permission_scope,
        user_agent,
        max_bytes,
        response_headers,
        follow,
        route,
        target_policy,
    } = options;
    let mut url = parse(&input.url)?;
    let request_deadline =
        timeout.and_then(|timeout| std::time::Instant::now().checked_add(timeout));
    let permission = Permission::new(
        capability,
        permission_scope
            .map(str::to_owned)
            .unwrap_or_else(|| url.origin().ascii_serialization()),
    );
    lease.execute(&permission, || {
        if max_bytes == 0 || max_bytes > MAX_RESOURCE_BYTES || input.body.len() > MAX_BODY_BYTES {
            return Err(Error::BudgetExceeded);
        }
        if !matches!(
            input.method.as_str(),
            "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD"
        ) || (matches!(input.method.as_str(), "GET" | "HEAD") && !input.body.is_empty())
        {
            return Err(Error::InvalidRequest);
        }
        let mut request_headers = reqwest::header::HeaderMap::new();
        if input.headers.len() > 16
            || input
                .headers
                .iter()
                .map(|(k, v)| k.len() + v.len())
                .sum::<usize>()
                > 8192
        {
            return Err(Error::BudgetExceeded);
        }
        for (name, value) in &input.headers {
            let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| Error::InvalidRequest)?;
            if matches!(
                name.as_str(),
                "host"
                    | "content-length"
                    | "connection"
                    | "transfer-encoding"
                    | "proxy-authorization"
                    | "proxy-connection"
                    | "upgrade"
                    | "te"
                    | "trailer"
            ) {
                return Err(Error::PermissionDenied);
            }
            if request_headers.contains_key(&name) {
                return Err(Error::InvalidRequest);
            }
            request_headers.insert(
                name,
                reqwest::header::HeaderValue::from_str(value).map_err(|_| Error::InvalidRequest)?,
            );
        }
        if response_headers.len() > 8
            || response_headers
                .iter()
                .any(|name| reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_err())
        {
            return Err(Error::InvalidRequest);
        }
        let effective_route = |hop_route: &Route| -> Route {
            match hop_route {
                Route::System if target_policy == TargetAddressPolicy::PublicOnly => Route::Direct,
                other => other.clone(),
            }
        };
        let build_client = |hop_route: &Route,
                            ua: &str,
                            pinned_addrs: Option<(&str, &[std::net::SocketAddr])>,
                            connect_timeout: Duration,
                            read_timeout: Duration| {
            let mut builder = add_acceptance_root(Client::builder())?
                .redirect(Policy::none())
                .user_agent(ua)
                .connect_timeout(connect_timeout.max(Duration::from_millis(1)))
                .timeout(read_timeout.max(Duration::from_millis(1)));
            if let Some((host, addrs)) = pinned_addrs {
                builder = builder.resolve_to_addrs(host, addrs);
            }
            builder = match hop_route {
                Route::System => {
                    if target_policy == TargetAddressPolicy::PublicOnly {
                        builder.no_proxy()
                    } else {
                        builder
                    }
                }
                Route::Direct => builder.no_proxy(),
                Route::Proxy(proxy) => builder
                    .no_proxy()
                    .proxy(reqwest::Proxy::all(proxy).map_err(|_| Error::InvalidRequest)?),
            };
            builder.build().map_err(|_| Error::InvalidRequest)
        };
        let resolve_client = |hop_route: &Route,
                              ua: &str,
                              pinned_addrs: Option<(&str, &[std::net::SocketAddr])>,
                              request_timeout: Option<Duration>,
                              connect_cap: Option<Duration>|
         -> Result<Client, Error> {
            let effective = effective_route(hop_route);
            let mut connect_timeout = match (pinned_addrs, request_timeout) {
                (Some(_), Some(limit)) => DEFAULT_CONNECT_TIMEOUT.min(limit),
                (_, _) => timeout.map_or(DEFAULT_CONNECT_TIMEOUT, |limit| {
                    DEFAULT_CONNECT_TIMEOUT.min(limit)
                }),
            };
            if let Some(cap) = connect_cap {
                connect_timeout = connect_timeout.min(cap);
            }
            let read_timeout = request_timeout
                .or(timeout)
                .map_or(DEFAULT_READ_TIMEOUT, |limit| {
                    DEFAULT_READ_TIMEOUT.min(limit)
                });
            if pinned_addrs.is_none() && connect_cap.is_none() {
                if let Some(cached) = batch.and_then(|batch| batch.get_cached(ua, &effective)) {
                    return Ok(cached);
                }
            }
            let client = build_client(&effective, ua, pinned_addrs, connect_timeout, read_timeout)?;
            if pinned_addrs.is_none() && connect_cap.is_none() {
                if let Some(batch) = batch {
                    batch.insert_cached(ua, &effective, &client);
                }
            }
            Ok(client)
        };
        let mut current_user_agent = user_agent;
        let mut static_client =
            if hop_resolver.is_none() && target_policy == TargetAddressPolicy::Any {
                Some(resolve_client(
                    &route,
                    current_user_agent,
                    None,
                    None,
                    None,
                )?)
            } else {
                None
            };
        for hop in 0..=10 {
            let mut request_timeout = lease.remaining()?;
            if let Some(deadline) = request_deadline {
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() {
                    *transport_failure = Some(TransportFailure::Timeout);
                    return Err(Error::Transport);
                }
                request_timeout = request_timeout.min(remaining);
            }
            let current_permission = Permission::new(
                capability,
                permission_scope
                    .map(str::to_owned)
                    .unwrap_or_else(|| url.origin().ascii_serialization()),
            );
            lease.check(Some(&current_permission))?;
            let mut fallback_wave: Option<(Route, String, Vec<std::net::SocketAddr>)> = None;
            let (client, mut hop_bridge) = if let Some(resolver) = hop_resolver.as_mut() {
                match resolver(url.as_str()) {
                    Ok(HopRoute::Static(hop_route)) => {
                        let pinned = match target_policy {
                            TargetAddressPolicy::Any => {
                                resolve_interleaved_direct_addrs_any(&url, &hop_route)
                            }
                            TargetAddressPolicy::PublicOnly => match hop_route {
                                Route::Direct | Route::System => {
                                    verify_and_pin_direct_public_target(
                                        &url,
                                        false,
                                        transport_failure,
                                    )?
                                }
                                Route::Proxy(_) => {
                                    verify_proxied_public_target(&url)?;
                                    None
                                }
                            },
                            TargetAddressPolicy::PublicDomainsAllowProxied => match hop_route {
                                Route::Direct => verify_and_pin_direct_public_target(
                                    &url,
                                    true,
                                    transport_failure,
                                )?,
                                Route::System | Route::Proxy(_) => {
                                    validate_public_target_url(&url)?;
                                    None
                                }
                            },
                        };
                        let (wave1_client, wave2) = if let Some((host, addrs)) = pinned {
                            if addrs.len() > 1 {
                                let wave1_len = if addrs[0].is_ipv6() != addrs[1].is_ipv6() {
                                    2
                                } else {
                                    1
                                };
                                let client = resolve_client(
                                    &hop_route,
                                    current_user_agent,
                                    Some((host.as_str(), &addrs[..wave1_len])),
                                    Some(request_timeout),
                                    Some(MULTI_ADDR_FIRST_CONNECT_TIMEOUT),
                                )?;
                                let rest = addrs[wave1_len..].to_vec();
                                let wave2 = (!rest.is_empty()).then_some((hop_route, host, rest));
                                (client, wave2)
                            } else {
                                let client = resolve_client(
                                    &hop_route,
                                    current_user_agent,
                                    Some((host.as_str(), addrs.as_slice())),
                                    Some(request_timeout),
                                    None,
                                )?;
                                (client, None)
                            }
                        } else {
                            let client = resolve_client(
                                &hop_route,
                                current_user_agent,
                                None,
                                Some(request_timeout),
                                None,
                            )?;
                            (client, None)
                        };
                        fallback_wave = wave2;
                        (wave1_client, None)
                    }
                    Ok(HopRoute::GuardedProxy {
                        host,
                        port,
                        acquire_dial_lease,
                        verify_after_transfer,
                    }) => {
                        match target_policy {
                            TargetAddressPolicy::Any => {}
                            TargetAddressPolicy::PublicOnly => {
                                verify_proxied_public_target(&url)?;
                            }
                            TargetAddressPolicy::PublicDomainsAllowProxied => {
                                validate_public_target_url(&url)?;
                            }
                        }
                        let bridge = GuardedDialBridge::start(
                            host,
                            port,
                            acquire_dial_lease,
                            verify_after_transfer,
                        )?;
                        let guarded_client = add_acceptance_root(Client::builder())?
                            .redirect(Policy::none())
                            .user_agent(current_user_agent)
                            .connect_timeout(
                                DEFAULT_CONNECT_TIMEOUT
                                    .min(request_timeout)
                                    .max(Duration::from_millis(1)),
                            )
                            .timeout(
                                DEFAULT_READ_TIMEOUT
                                    .min(request_timeout)
                                    .max(Duration::from_millis(1)),
                            )
                            .pool_max_idle_per_host(0)
                            .no_proxy()
                            .proxy(
                                reqwest::Proxy::all(bridge.proxy_url())
                                    .map_err(|_| Error::InvalidRequest)?,
                            )
                            .build()
                            .map_err(|_| Error::InvalidRequest)?;
                        (guarded_client, Some(bridge))
                    }
                    Err(err) => {
                        *route_error = Some(err);
                        return Err(Error::Transport);
                    }
                }
            } else if target_policy != TargetAddressPolicy::Any {
                let pinned = match target_policy {
                    TargetAddressPolicy::Any => None,
                    TargetAddressPolicy::PublicOnly => match route {
                        Route::Direct | Route::System => {
                            verify_and_pin_direct_public_target(&url, false, transport_failure)?
                        }
                        Route::Proxy(_) => {
                            verify_proxied_public_target(&url)?;
                            None
                        }
                    },
                    TargetAddressPolicy::PublicDomainsAllowProxied => match route {
                        Route::Direct => {
                            verify_and_pin_direct_public_target(&url, true, transport_failure)?
                        }
                        Route::System | Route::Proxy(_) => {
                            validate_public_target_url(&url)?;
                            None
                        }
                    },
                };
                if let Some((host, addrs)) = pinned {
                    if addrs.len() > 1 {
                        let wave1_len = if addrs[0].is_ipv6() != addrs[1].is_ipv6() {
                            2
                        } else {
                            1
                        };
                        let client = resolve_client(
                            &route,
                            current_user_agent,
                            Some((host.as_str(), &addrs[..wave1_len])),
                            Some(request_timeout),
                            Some(MULTI_ADDR_FIRST_CONNECT_TIMEOUT),
                        )?;
                        let rest = addrs[wave1_len..].to_vec();
                        if !rest.is_empty() {
                            fallback_wave = Some((route.clone(), host, rest));
                        }
                        (client, None)
                    } else {
                        (
                            resolve_client(
                                &route,
                                current_user_agent,
                                Some((host.as_str(), addrs.as_slice())),
                                Some(request_timeout),
                                None,
                            )?,
                            None,
                        )
                    }
                } else {
                    (
                        resolve_client(
                            &route,
                            current_user_agent,
                            None,
                            Some(request_timeout),
                            None,
                        )?,
                        None,
                    )
                }
            } else if let Some((host, addrs)) = resolve_interleaved_direct_addrs_any(&url, &route) {
                let wave1_len = if addrs[0].is_ipv6() != addrs[1].is_ipv6() {
                    2
                } else {
                    1
                };
                let client = resolve_client(
                    &route,
                    current_user_agent,
                    Some((host.as_str(), &addrs[..wave1_len])),
                    Some(request_timeout),
                    Some(MULTI_ADDR_FIRST_CONNECT_TIMEOUT),
                )?;
                let rest = addrs[wave1_len..].to_vec();
                if !rest.is_empty() {
                    fallback_wave = Some((route.clone(), host, rest));
                }
                (client, None)
            } else {
                (
                    static_client
                        .as_ref()
                        .expect("static client initialized when hop_resolver is None")
                        .clone(),
                    None,
                )
            };
            let sent_conditional_headers = request_headers.contains_key("if-none-match")
                || request_headers.contains_key("if-modified-since");
            if let Some(batch) = batch {
                batch.check_start(lease)?;
            }
            let method = reqwest::Method::from_bytes(input.method.as_bytes())
                .map_err(|_| Error::InvalidRequest)?;
            let send_outcome = client
                .request(method.clone(), url.clone())
                .headers(request_headers.clone())
                .body(input.body.clone())
                .timeout(request_timeout)
                .send();
            let send_outcome = match send_outcome {
                Ok(response) => Ok(response),
                Err(first_error) => {
                    if let Some((fb_route, fb_host, fb_addrs)) = fallback_wave.take() {
                        if matches!(input.method.as_str(), "GET" | "HEAD")
                            && (first_error.is_connect() || first_error.is_timeout())
                        {
                            let mut remaining_timeout = lease.remaining().unwrap_or(Duration::ZERO);
                            if let Some(deadline) = request_deadline {
                                remaining_timeout = remaining_timeout.min(
                                    deadline.saturating_duration_since(std::time::Instant::now()),
                                );
                            }
                            if remaining_timeout > Duration::from_millis(50) {
                                if let Ok(fb_client) = resolve_client(
                                    &fb_route,
                                    current_user_agent,
                                    Some((fb_host.as_str(), fb_addrs.as_slice())),
                                    Some(remaining_timeout),
                                    None,
                                ) {
                                    if let Some(batch) = batch {
                                        batch.check_start(lease)?;
                                    }
                                    fb_client
                                        .request(method, url.clone())
                                        .headers(request_headers.clone())
                                        .body(input.body.clone())
                                        .timeout(remaining_timeout)
                                        .send()
                                } else {
                                    Err(first_error)
                                }
                            } else {
                                Err(first_error)
                            }
                        } else {
                            Err(first_error)
                        }
                    } else {
                        Err(first_error)
                    }
                }
            };
            let mut response = match send_outcome {
                Ok(response) => response,
                Err(error) => {
                    if let Some(ref mut bridge) = hop_bridge {
                        if let Some(rejected) = bridge.take_dial_rejected() {
                            *route_error = Some(rejected);
                            return Err(Error::Transport);
                        }
                    }
                    let failure = diagnostics::sending(&error);
                    *transport_failure = Some(if hop_resolver.is_some() {
                        diagnostics::refine_connect(failure, &error)
                    } else {
                        failure
                    });
                    return Err(Error::Transport);
                }
            };
            if let Some(ref bridge) = hop_bridge {
                if let Err(err) = bridge.verify_after_transfer() {
                    *route_error = Some(err);
                    return Err(Error::Transport);
                }
            }
            lease.check(None)?;
            if follow && matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
                if hop == 10 {
                    return Err(Error::BudgetExceeded);
                }
                let location = response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or(Error::InvalidRequest)?;
                let next = url.join(location).map_err(|_| Error::InvalidRequest)?;
                if url.scheme() == "https" && next.scheme() != "https" {
                    return Err(Error::PermissionDenied);
                }
                // Builtin conditional GET validators, device headers, and custom
                // subscription User-Agent are origin-local metadata.
                if next.origin() != url.origin() {
                    request_headers.clear();
                    if current_user_agent != DEFAULT_CROSS_ORIGIN_USER_AGENT {
                        current_user_agent = DEFAULT_CROSS_ORIGIN_USER_AGENT;
                        if hop_resolver.is_none() && target_policy == TargetAddressPolicy::Any {
                            static_client = Some(resolve_client(
                                &route,
                                current_user_agent,
                                None,
                                None,
                                None,
                            )?);
                        }
                    }
                }
                let next_url = parse(next.as_str())?;
                if target_policy != TargetAddressPolicy::Any {
                    validate_public_target_url(&next_url)?;
                }
                url = next_url;
                continue;
            }
            let status = response.status().as_u16();
            if status == 429 {
                if let Some(batch) = batch.filter(|b| b.remaining.is_some()) {
                    batch
                        .limited
                        .store(true, std::sync::atomic::Ordering::Release);
                }
            }
            if status != 304
                && input.method != "HEAD"
                && response
                    .content_length()
                    .is_some_and(|n| n > max_bytes as u64)
            {
                return Err(Error::BudgetExceeded);
            }
            let mut headers = BTreeMap::new();
            let mut header_bytes = 0;
            for name in response_headers {
                let Some(first) = response.headers().get(*name) else {
                    continue;
                };
                // Only opt-in callers see Content-Encoding. Never present a malformed
                // or repeated coding as absent (identity) or just its first value.
                let mut value = first.to_str().ok();
                if name.eq_ignore_ascii_case("content-encoding") {
                    for extra in response.headers().get_all(*name).iter().skip(1) {
                        header_bytes += name.len() + extra.len();
                        value = None;
                    }
                    value = Some(value.unwrap_or_default());
                }
                if let Some(value) = value {
                    header_bytes += name.len() + first.len();
                    if header_bytes > 8192 {
                        return Err(Error::BudgetExceeded);
                    }
                    headers.insert(name.to_ascii_lowercase(), value.to_owned());
                }
            }
            let mut body = Vec::new();
            let mut buffer = [0u8; 8192];
            loop {
                lease.check(None)?;
                let count = response.read(&mut buffer).map_err(|error| {
                    *transport_failure = Some(diagnostics::reading(&error));
                    Error::Transport
                })?;
                if count == 0 {
                    break;
                }
                if count > max_bytes.saturating_sub(body.len()) {
                    return Err(Error::BudgetExceeded);
                }
                if let Some(batch) = batch {
                    batch.debit(count)?;
                }
                body.extend_from_slice(&buffer[..count]);
            }
            drop(response);
            if let Some(mut bridge) = hop_bridge {
                bridge.finish();
                if let Err(err) = bridge.verify_after_transfer() {
                    *route_error = Some(err);
                    return Err(Error::Transport);
                }
            }
            let bytes = body.len() + header_bytes;
            return Ok((
                Response {
                    status,
                    body,
                    headers,
                    sent_conditional_headers,
                },
                bytes,
            ));
        }
        Err(Error::BudgetExceeded)
    })
}

#[cfg(test)]
mod subscription_extra_header_tests {
    use super::*;
    use std::{
        collections::BTreeSet,
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::{atomic::AtomicBool, Arc},
    };
    use znet_client_core::capability::{Budget, Manager, Permission};

    #[test]
    fn main_policy_wire_budget_is_shared_without_refunds() {
        let batch = ConditionalGetBatch::bounded(10);
        std::thread::scope(|scope| {
            let a = scope.spawn(|| batch.debit(6));
            let b = scope.spawn(|| batch.debit(6));
            assert_ne!(a.join().unwrap().is_ok(), b.join().unwrap().is_ok());
        });
        assert_eq!(batch.debit(4), Ok(()));
        assert_eq!(batch.debit(1), Err(Error::BudgetExceeded));
        assert_eq!(ConditionalGetBatch::default().debit(11), Ok(()));
    }

    fn test_lease(origin: &str) -> Lease {
        let manager = Manager::default();
        let grants = BTreeSet::from([Permission::new("network.get", origin)]);
        let policy = manager
            .admit(
                "test.subscription.headers".into(),
                grants.clone(),
                grants.clone(),
                &grants,
            )
            .unwrap();
        policy.authorize(grants, Duration::from_secs(30)).unwrap();
        policy
            .begin(
                Budget {
                    calls: 4,
                    resource_bytes: MAX_BODY_BYTES,
                    timeout: Duration::from_secs(10),
                },
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap()
    }

    #[test]
    fn allows_whitelisted_device_headers_and_rejects_unlisted_headers() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let url = format!("http://{addr}/sub");
        let origin = format!("http://{addr}");

        // First verify disallowed header is rejected before any network I/O.
        let lease = test_lease(&origin);
        let mut forbidden = BTreeMap::new();
        forbidden.insert("authorization".into(), "Bearer secret".into());
        let err = get_conditional_in_batch_with_route_resolver_and_headers::<(), _>(
            &lease,
            &url,
            "ZNet-Sink/test",
            MAX_BODY_BYTES,
            &[],
            &Validators::default(),
            &forbidden,
            None,
            |_| Ok(HopRoute::Static(Route::Direct)),
        )
        .err()
        .expect("disallowed header must fail");
        assert!(matches!(
            err,
            RouteResolveError::Capability(Error::PermissionDenied)
        ));

        // Control characters in header values are rejected as InvalidRequest.
        let lease = test_lease(&origin);
        let mut invalid_val = BTreeMap::new();
        invalid_val.insert("x-hwid".into(), "abc\r\nX-Injected: 1".into());
        let err = get_conditional_in_batch_with_route_resolver_and_headers::<(), _>(
            &lease,
            &url,
            "ZNet-Sink/test",
            MAX_BODY_BYTES,
            &[],
            &Validators::default(),
            &invalid_val,
            None,
            |_| Ok(HopRoute::Static(Route::Direct)),
        )
        .err()
        .expect("disallowed header must fail");
        assert!(matches!(
            err,
            RouteResolveError::Capability(Error::InvalidRequest)
        ));

        // Now verify whitelisted headers are forwarded cleanly.
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut req_headers = BTreeMap::new();
            let mut line = String::new();
            let _ = reader.read_line(&mut line); // request line
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    req_headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                }
            }
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            req_headers
        });

        let lease = test_lease(&origin);
        let mut allowed = BTreeMap::new();
        allowed.insert("x-hwid".into(), "0123456789abcdef0123456789abcdef".into());
        allowed.insert("x-device-os".into(), "macos".into());
        allowed.insert("x-ver-os".into(), "1".into());
        allowed.insert("x-device-model".into(), "ZNet-Sink".into());

        let resp = get_conditional_in_batch_with_route_resolver_and_headers::<(), _>(
            &lease,
            &url,
            "ZNet-Sink/test",
            MAX_BODY_BYTES,
            &[],
            &Validators::default(),
            &allowed,
            None,
            |_| Ok(HopRoute::Static(Route::Direct)),
        )
        .unwrap()
        .take(&lease)
        .unwrap();
        assert_eq!(resp.status, 200);
        let seen = server.join().unwrap();
        assert_eq!(
            seen.get("x-hwid").map(String::as_str),
            Some("0123456789abcdef0123456789abcdef")
        );
        assert_eq!(seen.get("x-device-os").map(String::as_str), Some("macos"));
        assert_eq!(seen.get("x-ver-os").map(String::as_str), Some("1"));
        assert_eq!(
            seen.get("x-device-model").map(String::as_str),
            Some("ZNet-Sink")
        );
    }

    #[test]
    fn cross_origin_redirect_resets_custom_user_agent_to_default() {
        let target_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let target_addr = target_listener.local_addr().unwrap();
        let target_url = format!("http://{target_addr}/final");
        let target_origin = format!("http://{target_addr}");

        let redirect_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let redirect_addr = redirect_listener.local_addr().unwrap();
        let start_url = format!("http://{redirect_addr}/sub");
        let start_origin = format!("http://{redirect_addr}");

        let target_url_for_thread = target_url.clone();
        let redirect_server = std::thread::spawn(move || {
            let (mut stream, _) = redirect_listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut req_headers = BTreeMap::new();
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    req_headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                }
            }
            let reply = format!(
                "HTTP/1.1 302 Found\r\nLocation: {target_url_for_thread}\r\nContent-Length: 0\r\n\r\n"
            );
            let _ = stream.write_all(reply.as_bytes());
            req_headers
        });

        let target_server = std::thread::spawn(move || {
            let (mut stream, _) = target_listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut req_headers = BTreeMap::new();
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    req_headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                }
            }
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            req_headers
        });

        let manager = Manager::default();
        let grants = BTreeSet::from([
            Permission::new("network.get", &start_origin),
            Permission::new("network.get", &target_origin),
        ]);
        let policy = manager
            .admit(
                "test.cross.origin.ua".into(),
                grants.clone(),
                grants.clone(),
                &grants,
            )
            .unwrap();
        policy.authorize(grants, Duration::from_secs(30)).unwrap();
        let lease = policy
            .begin(
                Budget {
                    calls: 4,
                    resource_bytes: MAX_BODY_BYTES,
                    timeout: Duration::from_secs(10),
                },
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap();

        let resp = get_conditional_in_batch_with_route_resolver::<(), _>(
            &lease,
            &start_url,
            "CustomSecretSubUA/9.9",
            MAX_BODY_BYTES,
            &[],
            &Validators::default(),
            None,
            |_| Ok(HopRoute::Static(Route::Direct)),
        )
        .unwrap()
        .take(&lease)
        .unwrap();
        assert_eq!(resp.status, 200);

        let first_headers = redirect_server.join().unwrap();
        let second_headers = target_server.join().unwrap();
        assert_eq!(
            first_headers.get("user-agent").map(String::as_str),
            Some("CustomSecretSubUA/9.9")
        );
        assert_eq!(
            second_headers.get("user-agent").map(String::as_str),
            Some(DEFAULT_CROSS_ORIGIN_USER_AGENT)
        );
    }

    #[test]
    fn public_only_policy_rejects_non_public_ips_and_reserved_local_domains() {
        for blocked_url in [
            "http://127.0.0.1/feed",
            "http://127.255.255.254:8080/feed",
            "http://10.0.0.1/feed",
            "http://172.16.0.1/feed",
            "http://172.31.255.254/feed",
            "http://192.168.1.1/feed",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.64.0.1/feed",
            "http://0.0.0.0/feed",
            "http://[::1]/feed",
            "http://[::]/feed",
            "http://[fc00::1]/feed",
            "http://[fd12:3456::1]/feed",
            "http://[fe80::1]/feed",
            "http://[::ffff:127.0.0.1]/feed",
            "http://[::ffff:8.8.8.8]/feed",
            "http://localhost/feed",
            "http://sub.localhost/feed",
            "http://printer.local/feed",
            "http://metadata.internal/feed",
            "http://intranet/feed",
        ] {
            let parsed = parse(blocked_url).expect("URL must be syntactically valid");
            assert_eq!(
                validate_public_target_url(&parsed),
                Err(Error::PermissionDenied),
                "PublicOnly must reject {blocked_url}"
            );
        }

        for allowed_url in [
            "https://1.1.1.1/feed",
            "https://8.8.8.8/feed",
            "https://[2606:4700:4700::1111]/feed",
            "https://example.com/feed",
            "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geosite/cn.yaml",
        ] {
            let parsed = parse(allowed_url).expect("URL must be syntactically valid");
            assert_eq!(
                validate_public_target_url(&parsed),
                Ok(()),
                "PublicOnly must accept {allowed_url}"
            );
        }
    }

    #[test]
    fn public_only_direct_rejects_dns_rebinding_to_non_public_ip_with_zero_connections() {
        use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let target_url = format!("http://rebind.example.com:{port}/secret");

        struct ResetDns;
        impl Drop for ResetDns {
            fn drop(&mut self) {
                TEST_DNS_RESOLVER.with(|slot| *slot.borrow_mut() = None);
            }
        }
        let _reset = ResetDns;
        TEST_DNS_RESOLVER.with(|slot| {
            *slot.borrow_mut() = Some(Arc::new(move |_host, p| {
                Ok(vec![
                    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), p),
                    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), p),
                ])
            }));
        });

        let manager = Manager::default();
        let grants = BTreeSet::from([Permission::new("network.get", "*")]);
        let policy = manager
            .admit(
                "test.ssrf.dns".into(),
                grants.clone(),
                grants.clone(),
                &grants,
            )
            .unwrap();
        policy.authorize(grants, Duration::from_secs(30)).unwrap();
        let lease = policy
            .begin(
                Budget {
                    calls: 2,
                    resource_bytes: MAX_BODY_BYTES,
                    timeout: Duration::from_secs(5),
                },
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap();

        let err = get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
            &lease,
            &target_url,
            "ZNet-Sink/test",
            1024,
            &[],
            &Validators::default(),
            TargetAddressPolicy::PublicOnly,
            None,
            |_| Ok(HopRoute::Static(Route::Direct)),
        )
        .err()
        .expect("mixed public+loopback DNS answer must be rejected");
        assert!(matches!(
            err,
            RouteResolveError::Capability(Error::PermissionDenied)
        ));
        assert!(
            matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "loopback listener must receive 0 connections on DNS rebinding rejection"
        );
    }

    #[test]
    fn public_only_system_route_ignores_env_http_proxy_and_proxy_routes_reject_domains() {
        const CHILD: &str = "ZNET_TEST_A01_PUBLIC_ONLY_SYSTEM_NO_PROXY";
        if std::env::var_os(CHILD).is_none() {
            let env_proxy_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            env_proxy_listener.set_nonblocking(true).unwrap();
            let env_proxy_url = format!("http://{}", env_proxy_listener.local_addr().unwrap());
            let name = std::thread::current().name().unwrap().to_owned();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &name, "--nocapture"])
                .env(CHILD, "1")
                .env("HTTP_PROXY", &env_proxy_url)
                .env("http_proxy", &env_proxy_url)
                .env("ALL_PROXY", &env_proxy_url)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                matches!(env_proxy_listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
                "Route::System under PublicOnly must ignore HTTP_PROXY env var (0 connections)"
            );
            return;
        }

        use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};

        let target_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        target_listener.set_nonblocking(true).unwrap();
        let target_port = target_listener.local_addr().unwrap().port();

        struct ResetDns;
        impl Drop for ResetDns {
            fn drop(&mut self) {
                TEST_DNS_RESOLVER.with(|slot| *slot.borrow_mut() = None);
            }
        }
        let _reset = ResetDns;
        TEST_DNS_RESOLVER.with(|slot| {
            *slot.borrow_mut() = Some(Arc::new(move |host, p| {
                if host == "rebind-system.example.com" {
                    Ok(vec![SocketAddr::new(
                        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
                        p,
                    )])
                } else {
                    Ok(vec![SocketAddr::new(
                        IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
                        p,
                    )])
                }
            }));
        });

        let manager = Manager::default();
        let grants = BTreeSet::from([Permission::new("network.get", "*")]);
        let policy = manager
            .admit(
                "test.ssrf.system.noproxy".into(),
                grants.clone(),
                grants.clone(),
                &grants,
            )
            .unwrap();
        policy.authorize(grants, Duration::from_secs(30)).unwrap();
        let lease = policy
            .begin(
                Budget {
                    calls: 8,
                    resource_bytes: MAX_BODY_BYTES,
                    timeout: Duration::from_secs(5),
                },
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap();

        // 1. Route::System under PublicOnly with HTTP_PROXY set MUST NOT use env proxy,
        //    and MUST reject a domain that locally resolves to loopback.
        let err = get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
            &lease,
            &format!("http://rebind-system.example.com:{target_port}/secret"),
            "ZNet-Sink/test",
            1024,
            &[],
            &Validators::default(),
            TargetAddressPolicy::PublicOnly,
            None,
            |_| Ok(HopRoute::Static(Route::System)),
        )
        .err()
        .expect(
            "Route::System under PublicOnly must reject loopback DNS instead of using HTTP_PROXY",
        );
        assert!(matches!(
            err,
            RouteResolveError::Capability(Error::PermissionDenied)
        ));

        // 2. Explicit Route::Proxy and HopRoute::GuardedProxy MUST reject domain targets under PublicOnly.
        let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        proxy_listener.set_nonblocking(true).unwrap();
        let proxy_port = proxy_listener.local_addr().unwrap().port();
        let proxy_url = format!("http://127.0.0.1:{proxy_port}");

        let proxy_err = get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
            &lease,
            "https://provider.example.com/list.yaml",
            "ZNet-Sink/test",
            1024,
            &[],
            &Validators::default(),
            TargetAddressPolicy::PublicOnly,
            None,
            |_| Ok(HopRoute::Static(Route::Proxy(proxy_url.clone()))),
        )
        .err()
        .expect("Route::Proxy must reject domain targets under PublicOnly");
        assert!(matches!(
            proxy_err,
            RouteResolveError::Capability(Error::PermissionDenied)
        ));

        let guarded_err = get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
            &lease,
            "https://provider.example.com/list.yaml",
            "ZNet-Sink/test",
            1024,
            &[],
            &Validators::default(),
            TargetAddressPolicy::PublicOnly,
            None,
            |_| {
                Ok(HopRoute::GuardedProxy {
                    host: "127.0.0.1".to_string(),
                    port: proxy_port,
                    acquire_dial_lease: Arc::new(|| Ok(Box::new(()) as DialLease)),
                    verify_after_transfer: Arc::new(|| Ok(())),
                })
            },
        )
        .err()
        .expect("HopRoute::GuardedProxy must reject domain targets under PublicOnly");
        assert!(matches!(
            guarded_err,
            RouteResolveError::Capability(Error::PermissionDenied)
        ));

        // 3. Even for a literal public IP, Route::System under PublicOnly must ignore HTTP_PROXY
        //    and never reuse a cached Route::System client that had env proxy enabled.
        drop(lease);
        let batch = ConditionalGetBatch::default();
        let any_client = Client::builder().build().unwrap();
        batch.insert_cached("ZNet-Sink/test", &Route::System, &any_client);
        let short_lease = policy
            .begin(
                Budget {
                    calls: 2,
                    resource_bytes: MAX_BODY_BYTES,
                    timeout: Duration::from_millis(200),
                },
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap();
        let _ = get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
            &short_lease,
            "http://1.1.1.1:1/unreachable",
            "ZNet-Sink/test",
            1024,
            &[],
            &Validators::default(),
            TargetAddressPolicy::PublicOnly,
            Some(&batch),
            |_| Ok(HopRoute::Static(Route::System)),
        );

        assert!(
            matches!(proxy_listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "proxy listener must receive 0 connections when PublicOnly rejects domain target"
        );
        assert!(
            matches!(target_listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "loopback target listener must receive 0 connections"
        );

        // 4. Static check: verify_proxied_public_target allows literal public IPs only.
        assert_eq!(
            verify_proxied_public_target(&parse("https://1.1.1.1/feed").unwrap()),
            Ok(())
        );
        assert_eq!(
            verify_proxied_public_target(&parse("https://[2606:4700:4700::1111]/feed").unwrap()),
            Ok(())
        );
        assert_eq!(
            verify_proxied_public_target(&parse("https://example.com/feed").unwrap()),
            Err(Error::PermissionDenied)
        );
    }

    #[test]
    fn public_domains_allow_proxied_direct_allows_fake_ip_tun_while_blocking_literal_fake_ip_and_rebinding(
    ) {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};

        struct ResetDns;
        impl Drop for ResetDns {
            fn drop(&mut self) {
                TEST_DNS_RESOLVER.with(|slot| *slot.borrow_mut() = None);
            }
        }
        let _reset = ResetDns;

        // 1. Direct verification accepts Fake-IP 198.18.0.0/15 for validated public domains
        //    under PublicDomainsAllowProxied, while PublicOnly still rejects it.
        for fake_ip in [
            Ipv4Addr::new(198, 18, 0, 1),
            Ipv4Addr::new(198, 18, 3, 236),
            Ipv4Addr::new(198, 19, 255, 254),
        ] {
            TEST_DNS_RESOLVER.with(|slot| {
                *slot.borrow_mut() = Some(Arc::new(move |_host, p| {
                    Ok(vec![SocketAddr::new(IpAddr::V4(fake_ip), p)])
                }));
            });
            let url = parse("https://rules.example.com/list.yaml").unwrap();
            let mut tf = None;
            let pinned = verify_and_pin_direct_public_target(&url, true, &mut tf)
                .expect("Fake-IP TUN DNS answer must be allowed for validated public domain");
            assert_eq!(
                pinned,
                Some((
                    "rules.example.com".to_string(),
                    vec![SocketAddr::new(IpAddr::V4(fake_ip), 443)]
                ))
            );
            assert_eq!(
                verify_and_pin_direct_public_target(&url, false, &mut tf),
                Err(Error::PermissionDenied),
                "PublicOnly must still reject Fake-IP DNS answers"
            );
        }

        // 2. Literal 198.18.x.x URLs remain strictly rejected by validate_public_target_url
        //    and by direct verification even when allow_fake_ip_tun == true.
        for literal_fake in [
            "http://198.18.0.1/list.yaml",
            "https://198.18.3.236/list.yaml",
            "https://198.19.10.20/list.yaml",
        ] {
            let url = parse(literal_fake).unwrap();
            assert_eq!(
                validate_public_target_url(&url),
                Err(Error::PermissionDenied)
            );
            let mut tf = None;
            assert_eq!(
                verify_and_pin_direct_public_target(&url, true, &mut tf),
                Err(Error::PermissionDenied),
                "literal Fake-IP URL {literal_fake} must remain blocked"
            );
        }

        // 3. Direct DNS rebinding to any private/loopback/link-local/CGNAT/ULA/unspecified IP
        //    is still rejected with 0 connections.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let target_url = format!("http://rebind.example.com:{port}/rules.yaml");

        let manager = Manager::default();
        let grants = BTreeSet::from([Permission::new("network.get", "*")]);
        let policy = manager
            .admit(
                "test.ssrf.fakeip.rebind".into(),
                grants.clone(),
                grants.clone(),
                &grants,
            )
            .unwrap();
        policy.authorize(grants, Duration::from_secs(30)).unwrap();
        let lease = policy
            .begin(
                Budget {
                    calls: 16,
                    resource_bytes: MAX_BODY_BYTES,
                    timeout: Duration::from_secs(5),
                },
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap();

        for forbidden_ip in [
            IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1)),
            IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
            IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0)),
            IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            IpAddr::V6("fc00::1".parse().unwrap()),
            IpAddr::V6("fe80::1".parse().unwrap()),
        ] {
            TEST_DNS_RESOLVER.with(|slot| {
                *slot.borrow_mut() = Some(Arc::new(move |_host, p| {
                    Ok(vec![
                        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(198, 18, 1, 1)), p),
                        SocketAddr::new(forbidden_ip, p),
                    ])
                }));
            });
            let err = get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
                &lease,
                &target_url,
                "ZNet-Sink/test",
                1024,
                &[],
                &Validators::default(),
                TargetAddressPolicy::PublicDomainsAllowProxied,
                None,
                |_| Ok(HopRoute::Static(Route::Direct)),
            )
            .err()
            .expect("DNS rebinding to non-public non-Fake-IP must be rejected");
            assert!(
                matches!(err, RouteResolveError::Capability(Error::PermissionDenied)),
                "expected PermissionDenied for {forbidden_ip}, got {err:?}"
            );
        }
        assert!(
            matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "loopback listener must receive 0 connections on DNS rebinding rejection"
        );
    }

    #[test]
    fn public_domains_allow_proxied_permits_public_domains_via_proxy_and_blocks_private_targets_and_redirects(
    ) {
        use std::net::TcpListener;

        let secret_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        secret_listener.set_nonblocking(true).unwrap();
        let secret_addr = secret_listener.local_addr().unwrap();
        let secret_url = format!("http://{secret_addr}/secret");

        let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy_addr = proxy_listener.local_addr().unwrap();
        let proxy_url = format!("http://{proxy_addr}");

        let proxy_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let proxy_hits_thread = proxy_hits.clone();
        let secret_url_thread = secret_url.clone();
        let proxy_server = std::thread::spawn(move || {
            // Serve 4 legitimate proxied hops:
            // 1. Route::Proxy public domain -> 200 OK
            // 2. HopRoute::GuardedProxy public domain -> 200 OK
            // 3. Route::Proxy public domain -> 302 redirect to loopback (must block hop 1)
            // 4. Route::Proxy public domain -> 302 redirect to metadata.internal (must block hop 1)
            for idx in 0..4 {
                let (mut stream, _) = proxy_listener.accept().unwrap();
                proxy_hits_thread.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                let resp = match idx {
                    0 | 1 => "HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\npayload-ok".to_string(),
                    2 => format!(
                        "HTTP/1.1 302 Found\r\nLocation: {secret_url_thread}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    ),
                    _ => "HTTP/1.1 302 Found\r\nLocation: http://metadata.internal/latest\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                };
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let manager = Manager::default();
        let grants = BTreeSet::from([Permission::new("network.get", "*")]);
        let policy = manager
            .admit(
                "test.ssrf.proxied.domains".into(),
                grants.clone(),
                grants.clone(),
                &grants,
            )
            .unwrap();
        policy.authorize(grants, Duration::from_secs(30)).unwrap();
        let lease = policy
            .begin(
                Budget {
                    calls: 16,
                    resource_bytes: MAX_BODY_BYTES,
                    timeout: Duration::from_secs(10),
                },
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap();

        // 1. Blocked non-public/local targets fail BEFORE touching the proxy (0 proxy connections).
        for blocked in [
            secret_url.as_str(),
            "http://127.0.0.1/rules.yaml",
            "http://169.254.169.254/latest/meta-data/",
            "http://198.18.1.2/rules.yaml",
            "http://metadata.internal/rules.yaml",
            "http://localhost/rules.yaml",
            "http://printer.local/rules.yaml",
            "http://intranet/rules.yaml",
        ] {
            let p_url = proxy_url.clone();
            let err = get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
                &lease,
                blocked,
                "ZNet-Sink/test",
                1024,
                &[],
                &Validators::default(),
                TargetAddressPolicy::PublicDomainsAllowProxied,
                None,
                move |_| Ok(HopRoute::Static(Route::Proxy(p_url.clone()))),
            )
            .err()
            .expect("non-public target must be rejected before proxy dial");
            assert!(
                matches!(err, RouteResolveError::Capability(Error::PermissionDenied)),
                "expected PermissionDenied for {blocked}, got {err:?}"
            );
        }
        assert_eq!(proxy_hits.load(std::sync::atomic::Ordering::SeqCst), 0);

        // 2. Validated public domain succeeds through Route::Proxy.
        let p_url = proxy_url.clone();
        let resp = get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
            &lease,
            "http://provider.example.com/rules.yaml",
            "ZNet-Sink/test",
            1024,
            &[],
            &Validators::default(),
            TargetAddressPolicy::PublicDomainsAllowProxied,
            None,
            move |_| Ok(HopRoute::Static(Route::Proxy(p_url.clone()))),
        )
        .unwrap()
        .take(&lease)
        .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, b"payload-ok");

        // 3. Validated public domain succeeds through HopRoute::GuardedProxy.
        let guarded_resp = get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
            &lease,
            "http://provider.example.com/guarded-rules.yaml",
            "ZNet-Sink/test",
            1024,
            &[],
            &Validators::default(),
            TargetAddressPolicy::PublicDomainsAllowProxied,
            None,
            move |_| {
                Ok(HopRoute::GuardedProxy {
                    host: "127.0.0.1".to_string(),
                    port: proxy_addr.port(),
                    acquire_dial_lease: Arc::new(|| Ok(Box::new(()) as DialLease)),
                    verify_after_transfer: Arc::new(|| Ok(())),
                })
            },
        )
        .unwrap()
        .take(&lease)
        .unwrap();
        assert_eq!(guarded_resp.status, 200);
        assert_eq!(guarded_resp.body, b"payload-ok");

        // 4. Redirects to private/loopback/internal hosts are rejected before dialing hop 1.
        for _ in 0..2 {
            let p_url = proxy_url.clone();
            let err = get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
                &lease,
                "http://provider.example.com/redirect",
                "ZNet-Sink/test",
                1024,
                &[],
                &Validators::default(),
                TargetAddressPolicy::PublicDomainsAllowProxied,
                None,
                move |_| Ok(HopRoute::Static(Route::Proxy(p_url.clone()))),
            )
            .err()
            .expect("redirect to private/internal host must be rejected");
            assert!(matches!(
                err,
                RouteResolveError::Capability(Error::PermissionDenied)
            ));
        }

        proxy_server.join().unwrap();
        assert_eq!(proxy_hits.load(std::sync::atomic::Ordering::SeqCst), 4);
        assert!(
            matches!(secret_listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "secret loopback listener must receive 0 connections"
        );
    }

    #[test]
    fn public_domains_allow_proxied_system_route_preserves_env_proxy_for_public_domains() {
        const CHILD: &str = "ZNET_TEST_PUBLIC_DOMAINS_SYSTEM_PROXY";
        if std::env::var_os(CHILD).is_none() {
            let proxy_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let proxy_url = format!("http://{}", proxy_listener.local_addr().unwrap());
            let proxy_server = std::thread::spawn(move || {
                let (mut stream, _) = proxy_listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\nConnection: close\r\n\r\nsystem-ok",
                );
            });
            let name = std::thread::current().name().unwrap().to_owned();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &name, "--nocapture"])
                .env(CHILD, "1")
                .env("HTTP_PROXY", &proxy_url)
                .env("http_proxy", &proxy_url)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            proxy_server.join().unwrap();
            return;
        }

        let manager = Manager::default();
        let grants = BTreeSet::from([Permission::new("network.get", "*")]);
        let policy = manager
            .admit(
                "test.ssrf.system.proxy.allow".into(),
                grants.clone(),
                grants.clone(),
                &grants,
            )
            .unwrap();
        policy.authorize(grants, Duration::from_secs(30)).unwrap();
        let lease = policy
            .begin(
                Budget {
                    calls: 4,
                    resource_bytes: MAX_BODY_BYTES,
                    timeout: Duration::from_secs(10),
                },
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap();

        // Private target is rejected before touching HTTP_PROXY.
        let err = get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
            &lease,
            "http://127.0.0.1/secret",
            "ZNet-Sink/test",
            1024,
            &[],
            &Validators::default(),
            TargetAddressPolicy::PublicDomainsAllowProxied,
            None,
            |_| Ok(HopRoute::Static(Route::System)),
        )
        .err()
        .expect("private IP must be rejected under Route::System");
        assert!(matches!(
            err,
            RouteResolveError::Capability(Error::PermissionDenied)
        ));

        // Public domain uses HTTP_PROXY under Route::System.
        let resp = get_conditional_in_batch_with_route_resolver_and_policy::<(), _>(
            &lease,
            "http://provider.example.com/rules.yaml",
            "ZNet-Sink/test",
            1024,
            &[],
            &Validators::default(),
            TargetAddressPolicy::PublicDomainsAllowProxied,
            None,
            |_| Ok(HopRoute::Static(Route::System)),
        )
        .unwrap()
        .take(&lease)
        .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, b"system-ok");
    }

    #[test]
    fn interleave_dual_stack_addrs_alternates_families_and_preserves_order() {
        let v6a: std::net::SocketAddr = "[2001:db8::1]:443".parse().unwrap();
        let v6b: std::net::SocketAddr = "[2001:db8::2]:443".parse().unwrap();
        let v4a: std::net::SocketAddr = "198.51.100.1:443".parse().unwrap();
        let v4b: std::net::SocketAddr = "198.51.100.2:443".parse().unwrap();
        let v4c: std::net::SocketAddr = "198.51.100.3:443".parse().unwrap();

        assert_eq!(
            interleave_dual_stack_addrs(&[v6a, v6b, v4a, v4b, v4c]),
            vec![v6a, v4a, v6b, v4b, v4c]
        );
        assert_eq!(
            interleave_dual_stack_addrs(&[v4a, v4b, v6a]),
            vec![v6a, v4a, v4b]
        );
        // Single-family list stays unchanged.
        assert_eq!(interleave_dual_stack_addrs(&[v4a, v4b]), vec![v4a, v4b]);
    }

    #[test]
    fn dual_stack_ipv6_blackhole_falls_back_to_ipv4_within_two_seconds() {
        use std::io::{Read, Write};
        use std::net::{SocketAddr, TcpListener};

        // Healthy IPv4 loopback server.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let v4_addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let body = b"dual-stack-ipv4-ok";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(resp.as_bytes()).unwrap();
            stream.write_all(body).unwrap();
        });

        // RFC 3849 IPv6 documentation blackhole followed by healthy IPv4 address.
        let blackhole_v6: SocketAddr = format!("[2001:db8::1]:{}", v4_addr.port()).parse().unwrap();
        let interleaved = interleave_dual_stack_addrs(&[blackhole_v6, v4_addr]);
        assert_eq!(interleaved, vec![blackhole_v6, v4_addr]);

        let started = std::time::Instant::now();
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .connect_timeout(MULTI_ADDR_FIRST_CONNECT_TIMEOUT)
            .timeout(Duration::from_secs(5))
            .resolve_to_addrs("dualstack.example.test", &interleaved)
            .build()
            .unwrap();
        let url = format!("http://dualstack.example.test:{}/sub", v4_addr.port());
        let response = client.get(&url).send().unwrap();
        let elapsed = started.elapsed();

        assert_eq!(response.status().as_u16(), 200);
        assert_eq!(response.text().unwrap(), "dual-stack-ipv4-ok");
        assert!(
            elapsed <= Duration::from_secs(2),
            "dual-stack IPv6 blackhole + IPv4 healthy must complete <= 2s, took {elapsed:?}"
        );
        server.join().unwrap();
    }
}
