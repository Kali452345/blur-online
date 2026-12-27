//! Tolerant parsing of `easytier-cli --output json` for EasyTier 2.6.4.
//!
//! The CLI renders human units in peer JSON ("1.44 kB", "0.0%", "-"), so every
//! scalar is treated as text and normalized here. Raw JSON is never logged:
//! `easytier-cli node` embeds the network secret in its config dump.

use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct NodeInfo {
    #[serde(default)]
    pub ipv4_addr: Option<String>,
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub listeners: Vec<String>,
    #[serde(default)]
    pub stun_info: StunInfo,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StunInfo {
    #[serde(default)]
    pub udp_nat_type: i32,
    #[serde(default)]
    pub tcp_nat_type: i32,
    #[serde(default)]
    pub public_ip: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PeerInfo {
    #[serde(default)]
    pub cidr: String,
    #[serde(default)]
    pub ipv4: String,
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub cost: String,
    #[serde(default)]
    pub lat_ms: String,
    #[serde(default)]
    pub loss_rate: String,
    #[serde(default)]
    pub rx_bytes: String,
    #[serde(default)]
    pub tx_bytes: String,
    #[serde(default)]
    pub tunnel_proto: String,
    #[serde(default)]
    pub nat_type: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub version: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StatEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub value: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Local,
    Server,
    Direct,
    Relay,
    Other,
}

impl PeerInfo {
    pub fn role(&self, relay_hostname: &str) -> Role {
        if self.cost.eq_ignore_ascii_case("local") {
            Role::Local
        } else if self.hostname == relay_hostname {
            Role::Server
        } else if self.cost.starts_with("p2p") {
            Role::Direct
        } else if self.cost.starts_with("relay") {
            Role::Relay
        } else {
            Role::Other
        }
    }

    pub fn latency_ms(&self) -> Option<f64> {
        self.lat_ms.parse().ok()
    }

    pub fn loss_percent(&self) -> Option<f64> {
        self.loss_rate.trim_end_matches('%').parse().ok()
    }

    pub fn rx(&self) -> u64 {
        parse_size(&self.rx_bytes)
    }

    pub fn tx(&self) -> u64 {
        parse_size(&self.tx_bytes)
    }

    /// EasyTier reports `udp` / `tcp` / `udp,tcp` for direct tunnels and an
    /// empty string for relayed paths.
    pub fn protocol(&self) -> &str {
        if self.tunnel_proto.is_empty() {
            "relay"
        } else {
            &self.tunnel_proto
        }
    }
}

pub fn parse_node(json: &str) -> Result<NodeInfo, serde_json::Error> {
    serde_json::from_str(json)
}

pub fn parse_peers(json: &str) -> Result<Vec<PeerInfo>, serde_json::Error> {
    let raw: Vec<Value> = serde_json::from_str(json)?;
    Ok(raw
        .into_iter()
        .map(|v| PeerInfo {
            cidr: text(&v, "cidr"),
            ipv4: text(&v, "ipv4"),
            hostname: text(&v, "hostname"),
            cost: text(&v, "cost"),
            lat_ms: text(&v, "lat_ms"),
            loss_rate: text(&v, "loss_rate"),
            rx_bytes: text(&v, "rx_bytes"),
            tx_bytes: text(&v, "tx_bytes"),
            tunnel_proto: text(&v, "tunnel_proto"),
            nat_type: text(&v, "nat_type"),
            id: text(&v, "id"),
            version: text(&v, "version"),
        })
        .collect())
}

/// Our own overlay address, from the `Local` row of the peer list. Reading it
/// here saves a separate `node` call, and each CLI call is a whole process.
pub fn local_address(peers: &[PeerInfo]) -> Option<String> {
    let me = peers
        .iter()
        .find(|p| p.cost.eq_ignore_ascii_case("local"))?;
    [&me.cidr, &me.ipv4]
        .into_iter()
        .find(|ip| crate::voice::player_ip(ip).is_some())
        .cloned()
}

pub fn parse_stats(json: &str) -> Result<Vec<StatEntry>, serde_json::Error> {
    serde_json::from_str(json)
}

fn text(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// Parse CLI size strings such as `0 B`, `1.44 kB`, `2.10 MB`.
pub fn parse_size(s: &str) -> u64 {
    let s = s.trim();
    if s.is_empty() || s == "-" {
        return 0;
    }
    let split = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let value: f64 = num.parse().unwrap_or(0.0);
    let mult = match unit.trim().to_ascii_lowercase().as_str() {
        "b" | "" => 1.0,
        "kb" | "kib" => 1024.0,
        "mb" | "mib" => 1024.0 * 1024.0,
        "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    (value * mult) as u64
}

pub fn nat_type_name(code: i32) -> &'static str {
    match code {
        1 => "Open internet",
        2 => "No PAT",
        3 => "Full cone",
        4 => "Restricted cone",
        5 => "Port-restricted cone",
        6 => "Symmetric",
        7 => "Symmetric UDP firewall",
        8 | 9 => "Symmetric (easy)",
        _ => "Unknown",
    }
}

/// The relay is identified by name, never by its editable virtual IP.
pub fn relay_peer<'a>(peers: &'a [PeerInfo], relay_hostname: &str) -> Option<&'a PeerInfo> {
    peers.iter().find(|p| p.hostname == relay_hostname)
}

pub fn game_players<'a>(peers: &'a [PeerInfo], relay_hostname: &str) -> Vec<&'a PeerInfo> {
    peers
        .iter()
        .filter(|p| p.role(relay_hostname) != Role::Local && p.hostname != relay_hostname)
        .collect()
}

pub fn stat<'a>(stats: &'a [StatEntry], name: &str) -> Option<f64> {
    stats.iter().find(|s| s.name == name).map(|s| s.value)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEERS: &str = r#"[
      {"cidr":"10.77.50.2/24","ipv4":"10.77.50.2","hostname":"gamer-pc","cost":"p2p",
       "lat_ms":"31.40","loss_rate":"0.0%","rx_bytes":"1.44 kB","tx_bytes":"2.00 kB",
       "tunnel_proto":"udp","nat_type":"Symmetric","id":"1","version":"2.6.4-8428a89d"},
      {"cidr":"10.77.50.1/24","ipv4":"10.77.50.1","hostname":"blur-relay","cost":"relay(2)",
       "lat_ms":"-","loss_rate":"-","rx_bytes":"-","tx_bytes":"-",
       "tunnel_proto":"","nat_type":"NoPAT","id":"2","version":"2.6.4-8428a89d"},
      {"cidr":"10.77.50.5/24","ipv4":"10.77.50.5","hostname":"me","cost":"Local",
       "lat_ms":"-","loss_rate":"-","rx_bytes":"-","tx_bytes":"-",
       "tunnel_proto":"","nat_type":"Symmetric","id":"3","version":"2.6.4-8428a89d"}
    ]"#;

    #[test]
    fn parses_peer_units_and_roles() {
        let peers = parse_peers(PEERS).unwrap();
        assert_eq!(peers.len(), 3);
        assert_eq!(peers[0].latency_ms(), Some(31.4));
        assert_eq!(peers[0].loss_percent(), Some(0.0));
        assert_eq!(peers[0].rx(), 1474);
        assert_eq!(peers[0].role("blur-relay"), Role::Direct);
        assert_eq!(peers[1].role("blur-relay"), Role::Server);
        assert_eq!(peers[2].role("blur-relay"), Role::Local);
        assert_eq!(local_address(&peers).as_deref(), Some("10.77.50.5/24"));
        // No lease yet, and never someone else's address.
        assert_eq!(local_address(&peers[..2]), None);
        assert_eq!(
            relay_peer(&peers, "blur-relay").unwrap().ipv4,
            "10.77.50.1"
        );
        assert_eq!(game_players(&peers, "blur-relay").len(), 1);
    }

    #[test]
    fn size_and_nat_helpers() {
        assert_eq!(parse_size("0 B"), 0);
        assert_eq!(parse_size("-"), 0);
        assert_eq!(parse_size("1.44 kB"), 1474);
        assert_eq!(parse_size("2 MB"), 2 * 1024 * 1024);
        assert_eq!(nat_type_name(6), "Symmetric");
        assert_eq!(nat_type_name(99), "Unknown");
    }

    #[test]
    fn node_parser_ignores_secret_fields() {
        let node = parse_node(
            r#"{"ipv4_addr":"10.77.50.7/24","hostname":"pc","version":"2.6.4-8428a89d",
                "stun_info":{"udp_nat_type":2,"tcp_nat_type":0,"public_ip":["1.2.3.4"]},
                "config":"network_secret = \"do-not-log\""}"#,
        )
        .unwrap();
        assert_eq!(node.ipv4_addr.as_deref(), Some("10.77.50.7/24"));
        assert_eq!(node.stun_info.udp_nat_type, 2);
    }
}
