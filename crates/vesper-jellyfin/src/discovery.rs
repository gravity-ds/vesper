//! Jellyfin LAN auto-discovery.
//!
//! Jellyfin servers listen on UDP port 7359 and answer the broadcast query
//! `who is JellyfinServer?` with a small JSON document describing their
//! advertised address, server id and friendly name.
//!
//! Linux/Android and multi-homed macOS/Windows hosts often drop or misroute a
//! limited broadcast sent from the wildcard address. We therefore open one UDP
//! socket per active IPv4 interface (bound to that interface's address) and
//! send the query to the interface's directed subnet broadcast from it, plus a
//! wildcard socket that sends the limited broadcast. Replies from all sockets
//! are collected concurrently, and a structured diagnostic report is returned
//! so the UI can explain exactly what was attempted.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use url::Url;

/// Fixed Jellyfin client-discovery UDP port.
pub const DISCOVERY_PORT: u16 = 7359;
/// Query understood by Jellyfin's `AutoDiscoveryHost` (case-insensitive).
const DISCOVERY_QUERY: &[u8] = b"who is JellyfinServer?";
/// Re-send the broadcast a few times during the listen window so one lost
/// datagram does not hide a server.
const RESEND_INTERVAL: Duration = Duration::from_millis(450);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredServer {
    /// Reachable server URL (e.g. `http://192.168.1.20:8096`).
    pub url: String,
    pub name: String,
    pub id: Option<String>,
    pub endpoint_address: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryInterfaceReport {
    pub name: String,
    pub address: String,
    pub broadcast: Option<String>,
    pub bound: bool,
    pub packets_sent: u32,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryDiagnostics {
    pub elapsed_ms: u64,
    /// Active non-loopback IPv4 interfaces inspected.
    pub interfaces: Vec<DiscoveryInterfaceReport>,
    /// Whether the wildcard socket was created and the limited broadcast sent.
    pub limited_broadcast_sent: bool,
    /// Total UDP datagrams sent (all sockets, including retries).
    pub packets_sent: u32,
    /// Raw datagrams received (including duplicates/non-Jellyfin replies).
    pub responses_received: u32,
    /// Unique Jellyfin servers parsed from replies.
    pub servers_found: u32,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct DiscoveryOutcome {
    pub servers: Vec<DiscoveredServer>,
    pub diagnostics: DiscoveryDiagnostics,
}

#[derive(Debug, Deserialize)]
struct DiscoveryReply {
    #[serde(rename = "Address", default)]
    address: Option<String>,
    #[serde(rename = "Id", default)]
    id: Option<String>,
    #[serde(rename = "Name", default)]
    name: Option<String>,
    #[serde(rename = "EndpointAddress", default)]
    endpoint_address: Option<String>,
}

struct InterfaceSocket {
    report: DiscoveryInterfaceReport,
    socket: Arc<UdpSocket>,
    targets: Vec<Ipv4Addr>,
}

/// Broadcasts the discovery query and collects replies until `timeout` expires.
pub async fn discover_local(timeout: Duration) -> Vec<DiscoveredServer> {
    discover_local_detailed(timeout).await.servers
}

/// Same as [`discover_local`], but also returns structured diagnostics for the
/// UI and logs (interfaces, sockets, send errors, counts, timing).
pub async fn discover_local_detailed(timeout: Duration) -> DiscoveryOutcome {
    let started = Instant::now();
    let deadline = started + timeout;
    let mut diagnostics = DiscoveryDiagnostics::default();
    let mut sockets: Vec<InterfaceSocket> = Vec::new();

    for iface in active_ipv4_interfaces() {
        let broadcast = iface.broadcast;
        let mut report = DiscoveryInterfaceReport {
            name: iface.name.clone(),
            address: iface.ip.to_string(),
            broadcast: broadcast.map(|b| b.to_string()),
            bound: false,
            packets_sent: 0,
            errors: Vec::new(),
        };
        let Some(broadcast) = broadcast else {
            report.errors.push("no IPv4 broadcast address (point-to-point interface)".into());
            diagnostics.interfaces.push(report);
            continue;
        };
        match UdpSocket::bind(SocketAddrV4::new(iface.ip, 0)).await {
            Ok(socket) => {
                if let Err(err) = socket.set_broadcast(true) {
                    report.errors.push(format!("broadcast option: {err}"));
                }
                report.bound = true;
                // A socket bound to the interface address is the only reliable
                // way to make the OS emit the packet on that interface.
                sockets.push(InterfaceSocket {
                    report,
                    socket: Arc::new(socket),
                    targets: vec![broadcast, Ipv4Addr::BROADCAST],
                });
            }
            Err(err) => {
                report.errors.push(format!("bind {}: {err}", iface.ip));
                diagnostics.interfaces.push(report);
                continue;
            }
        }
    }

    // A wildcard socket catches servers that answer the limited broadcast and
    // acts as a fallback on hosts where binding an interface address fails or
    // the interface list is unavailable (e.g. restricted Android networks).
    let wildcard = match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await {
        Ok(socket) => {
            if let Err(err) = socket.set_broadcast(true) {
                diagnostics
                    .notes
                    .push(format!("wildcard broadcast option: {err}"));
            }
            // Give the wildcard socket its own report-like entry in `notes`
            // only; interfaces stay a list of real network interfaces.
            Some(Arc::new(socket))
        }
        Err(err) => {
            diagnostics
                .notes
                .push(format!("wildcard UDP socket bind failed: {err}"));
            None
        }
    };
    if wildcard.is_some() && sockets.is_empty() {
        diagnostics
            .notes
            .push("no broadcast-capable IPv4 interfaces found; using limited broadcast only".into());
    }

    if sockets.is_empty() && wildcard.is_none() {
        diagnostics.elapsed_ms = started.elapsed().as_millis() as u64;
        return DiscoveryOutcome {
            servers: Vec::new(),
            diagnostics,
        };
    }

    let (tx, mut rx) = mpsc::unbounded_channel::<DiscoveredServer>();
    let mut receive_tasks = Vec::new();
    for entry in &sockets {
        receive_tasks.push(spawn_receiver(Arc::clone(&entry.socket), tx.clone()));
    }
    if let Some(socket) = &wildcard {
        receive_tasks.push(spawn_receiver(Arc::clone(socket), tx.clone()));
    }
    drop(tx);

    // Wildcard targets: limited broadcast plus all directed broadcasts.
    let mut wildcard_targets = vec![Ipv4Addr::BROADCAST];
    for entry in &sockets {
        for target in &entry.targets {
            if !wildcard_targets.contains(target) {
                wildcard_targets.push(*target);
            }
        }
    }

    let mut found: HashMap<String, DiscoveredServer> = HashMap::new();
    let mut last_send: Option<Instant> = None;

    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let should_send = last_send
            .map(|sent| now.duration_since(sent) >= RESEND_INTERVAL)
            .unwrap_or(true);
        if should_send {
            last_send = Some(now);
            for entry in &mut sockets {
                for target in &entry.targets {
                    let addr = SocketAddr::V4(SocketAddrV4::new(*target, DISCOVERY_PORT));
                    match entry.socket.send_to(DISCOVERY_QUERY, addr).await {
                        Ok(_) => {
                            entry.report.packets_sent += 1;
                            diagnostics.packets_sent += 1;
                        }
                        Err(err) => {
                            let message = format!("send {addr} failed: {err}");
                            tracing::debug!(
                                "discovery: {} {}",
                                entry.report.name,
                                message
                            );
                            if entry.report.errors.len() < 8
                                && !entry.report.errors.contains(&message)
                            {
                                entry.report.errors.push(message);
                            }
                        }
                    }
                }
            }
            if let Some(socket) = &wildcard {
                for target in &wildcard_targets {
                    let addr = SocketAddr::V4(SocketAddrV4::new(*target, DISCOVERY_PORT));
                    match socket.send_to(DISCOVERY_QUERY, addr).await {
                        Ok(_) => {
                            diagnostics.packets_sent += 1;
                            diagnostics.limited_broadcast_sent |=
                                *target == Ipv4Addr::BROADCAST;
                        }
                        Err(err) => {
                            let message = format!("wildcard send {addr} failed: {err}");
                            tracing::debug!("discovery: {message}");
                            if diagnostics.notes.len() < 12
                                && !diagnostics.notes.contains(&message)
                            {
                                diagnostics.notes.push(message);
                            }
                        }
                    }
                }
            }
        }

        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let next_send_in = last_send
            .map(|sent| (sent + RESEND_INTERVAL).saturating_duration_since(now))
            .unwrap_or(Duration::ZERO);
        let wait = deadline.saturating_duration_since(now).min(next_send_in);
        if wait.is_zero() {
            continue;
        }
        match tokio::time::timeout(wait, rx.recv()).await {
            Ok(Some(server)) => {
                diagnostics.responses_received += 1;
                let key = server
                    .id
                    .clone()
                    .filter(|id| !id.is_empty())
                    .unwrap_or_else(|| server.url.clone());
                found.entry(key).or_insert(server);
            }
            Ok(None) => break,
            Err(_) => {}
        }
    }

    for task in receive_tasks {
        task.abort();
    }

    // Combine reports: interfaces skipped/bind-failed above plus bound sockets
    // with their refreshed packet counters and any send errors.
    let initial_interfaces = std::mem::take(&mut diagnostics.interfaces);
    diagnostics.interfaces = initial_interfaces
        .into_iter()
        .chain(sockets.iter().map(|entry| entry.report.clone()))
        .collect();
    diagnostics.interfaces.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then_with(|| a.address.cmp(&b.address))
    });

    let mut servers: Vec<DiscoveredServer> = found.into_values().collect();
    servers.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.url.cmp(&b.url))
    });
    diagnostics.servers_found = servers.len() as u32;
    diagnostics.elapsed_ms = started.elapsed().as_millis() as u64;
    tracing::info!(
        "discovery: {} interface(s), {} packet(s), {} response(s), {} server(s) in {}ms",
        diagnostics.interfaces.len(),
        diagnostics.packets_sent,
        diagnostics.responses_received,
        diagnostics.servers_found,
        diagnostics.elapsed_ms
    );
    DiscoveryOutcome {
        servers,
        diagnostics,
    }
}

fn spawn_receiver(
    socket: Arc<UdpSocket>,
    tx: mpsc::UnboundedSender<DiscoveredServer>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut buf = [0u8; 4096];
        loop {
            match socket.recv_from(&mut buf).await {
                Ok((len, source)) => {
                    if let Some(server) = parse_reply(&buf[..len], source.ip()) {
                        if tx.send(server).is_err() {
                            return;
                        }
                    }
                }
                // A transient ICMP error (e.g. host unreachable on one
                // interface) must not stop us from collecting replies on the
                // other interfaces.
                Err(err) => {
                    tracing::debug!("discovery: recv failed: {err}");
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            }
        }
    })
}

struct ActiveInterface {
    name: String,
    ip: Ipv4Addr,
    broadcast: Option<Ipv4Addr>,
}

fn active_ipv4_interfaces() -> Vec<ActiveInterface> {
    let mut interfaces = Vec::new();
    match if_addrs::get_if_addrs() {
        Ok(list) => {
            for iface in list {
                let if_addrs::IfAddr::V4(v4) = iface.addr else {
                    continue;
                };
                if v4.ip.is_loopback() || v4.ip.is_unspecified() {
                    continue;
                }
                let mask = u32::from(v4.netmask);
                let broadcast = v4.broadcast.or_else(|| {
                    if mask == 0 || mask == u32::MAX {
                        None
                    } else {
                        Some(Ipv4Addr::from(u32::from(v4.ip) | !mask))
                    }
                });
                let broadcast = broadcast.filter(|b| *b != v4.ip && !b.is_unspecified());
                interfaces.push(ActiveInterface {
                    name: iface.name,
                    ip: v4.ip,
                    broadcast,
                });
            }
        }
        Err(err) => tracing::debug!("discovery: interface enumeration failed: {err}"),
    }
    interfaces.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.ip.cmp(&b.ip)));
    interfaces.dedup_by(|a, b| a.name == b.name && a.ip == b.ip);
    interfaces
}

/// All IPv4 broadcast destinations to probe (kept for tests/callers that only
/// need the computed targets).
#[allow(dead_code)]
fn broadcast_targets() -> Vec<Ipv4Addr> {
    let mut targets = vec![Ipv4Addr::BROADCAST];
    for iface in active_ipv4_interfaces() {
        if let Some(broadcast) = iface.broadcast {
            if broadcast != iface.ip {
                targets.push(broadcast);
            }
        }
    }
    targets.sort();
    targets.dedup();
    targets
}

fn parse_reply(data: &[u8], source: IpAddr) -> Option<DiscoveredServer> {
    let text = std::str::from_utf8(data)
        .ok()?
        .trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let reply: DiscoveryReply = serde_json::from_str(text).ok()?;
    if reply.address.is_none()
        && reply.endpoint_address.is_none()
        && reply.name.is_none()
        && reply.id.is_none()
    {
        return None;
    }
    let source_v4 = match source {
        IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    };

    let advertised = reply
        .address
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            reply
                .endpoint_address
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
        });
    let url = candidate_url(advertised, source_v4)?;

    let name = reply
        .name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("Jellyfin")
        .to_string();

    Some(DiscoveredServer {
        url,
        name,
        id: reply
            .id
            .map(|id| id.trim().to_string())
            .filter(|id| !id.is_empty()),
        endpoint_address: reply
            .endpoint_address
            .map(|addr| addr.trim().to_string())
            .filter(|addr| !addr.is_empty()),
    })
}

/// Turns the advertised address into a URL the client can actually try.
///
/// A server configured with a loopback address advertises that loopback
/// address, which is useless on a remote client; in that case the host is
/// replaced by the datagram's source address while keeping scheme, port and
/// base path. Without an advertised address we fall back to the source host
/// on Jellyfin's default port.
fn candidate_url(advertised: Option<&str>, source: Option<Ipv4Addr>) -> Option<String> {
    let raw = advertised.unwrap_or("").trim();
    if raw.is_empty() {
        return source.map(|ip| format!("http://{ip}:8096"));
    }
    let with_scheme = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("http://{raw}")
    };
    let mut url = match Url::parse(&with_scheme) {
        Ok(url) => url,
        Err(_) => return source.map(|ip| format!("http://{ip}:8096")),
    };
    if !matches!(url.scheme(), "http" | "https") {
        return source.map(|ip| format!("http://{ip}:8096"));
    }
    let host = url.host_str().unwrap_or("").to_string();
    let is_loopback = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .map(|ip| ip.is_loopback() || ip.is_unspecified())
            .unwrap_or(false);
    if is_loopback {
        if let Some(ip) = source {
            if url.set_host(Some(&ip.to_string())).is_err() {
                return Some(format!("http://{ip}:8096"));
            }
        }
    }
    let mut out = url.to_string();
    while out.ends_with('/') {
        out.pop();
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_jellyfin_reply() {
        let reply = br#"{"Address":"http://192.168.1.20:8096","Id":"abc123","Name":"Jellyfin","EndpointAddress":null}"#;
        let server = parse_reply(reply, "192.168.1.20".parse().unwrap()).expect("reply");
        assert_eq!(server.url, "http://192.168.1.20:8096");
        assert_eq!(server.name, "Jellyfin");
        assert_eq!(server.id.as_deref(), Some("abc123"));
        assert_eq!(server.endpoint_address, None);
    }

    #[test]
    fn replaces_loopback_host_with_source_address() {
        let reply = br#"{"Address":"http://localhost:8096/jellyfin","Id":"x","Name":"Home"}"#;
        let server = parse_reply(reply, "192.168.1.55".parse().unwrap()).expect("reply");
        assert_eq!(server.url, "http://192.168.1.55:8096/jellyfin");
        assert_eq!(server.name, "Home");
    }

    #[test]
    fn falls_back_to_source_host_when_address_missing() {
        let reply = br#"{"Address":"","Id":"x","Name":"Box"}"#;
        let server = parse_reply(reply, "10.0.0.7".parse().unwrap()).expect("reply");
        assert_eq!(server.url, "http://10.0.0.7:8096");
    }

    #[test]
    fn accepts_address_without_scheme() {
        let reply = br#"{"Address":"192.168.0.10:8096","Id":null,"Name":"Box"}"#;
        let server = parse_reply(reply, "192.168.0.10".parse().unwrap()).expect("reply");
        assert_eq!(server.url, "http://192.168.0.10:8096");
        assert_eq!(server.id, None);
    }

    #[test]
    fn uses_endpoint_address_as_fallback() {
        let reply = br#"{"Address":null,"EndpointAddress":"192.168.0.11:8920","Id":"n","Name":"HTTPS box"}"#;
        let server = parse_reply(reply, "192.168.0.11".parse().unwrap()).expect("reply");
        assert_eq!(server.url, "http://192.168.0.11:8920");
    }

    #[test]
    fn ignores_non_jellyfin_datagrams() {
        assert!(parse_reply(b"not json", "192.168.0.2".parse().unwrap()).is_none());
        assert!(parse_reply(b"{\"foo\":1}", "192.168.0.2".parse().unwrap()).is_none());
    }

    #[test]
    fn trims_nul_padding_and_whitespace() {
        let reply = b"  {\"Address\":\"192.168.1.9:8096\",\"Name\":\"TV\"}\0\0\n";
        let server = parse_reply(reply, "192.168.1.9".parse().unwrap()).expect("reply");
        assert_eq!(server.url, "http://192.168.1.9:8096");
        assert_eq!(server.name, "TV");
    }

    #[tokio::test]
    async fn diagnostics_do_not_duplicate_interfaces() {
        let outcome = discover_local_detailed(Duration::from_millis(140)).await;
        let mut keys: Vec<(String, String)> = outcome
            .diagnostics
            .interfaces
            .iter()
            .map(|iface| (iface.name.clone(), iface.address.clone()))
            .collect();
        let total = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), total, "each interface must be reported once");
        assert_eq!(
            outcome.servers.len(),
            outcome.diagnostics.servers_found as usize
        );
        assert_eq!(outcome.diagnostics.servers_found as usize, outcome.servers.len());
    }

    #[test]
    fn active_interface_reports_are_well_formed() {
        // The diagnostics object must always serialize with camelCase fields
        // for the frontend contract.
        let diag = DiscoveryDiagnostics {
            elapsed_ms: 42,
            interfaces: vec![DiscoveryInterfaceReport {
                name: "en0".into(),
                address: "192.168.1.2".into(),
                broadcast: Some("192.168.1.255".into()),
                bound: true,
                packets_sent: 3,
                errors: vec![],
            }],
            limited_broadcast_sent: true,
            packets_sent: 6,
            responses_received: 2,
            servers_found: 1,
            notes: vec![],
        };
        let json = serde_json::to_string(&diag).unwrap();
        assert!(json.contains("\"limitedBroadcastSent\":true"));
        assert!(json.contains("\"packetsSent\":6"));
        assert!(json.contains("\"serversFound\":1"));
    }
}
