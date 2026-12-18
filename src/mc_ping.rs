//! Lightweight pure-Rust Minecraft Server List Ping (SLP) for live play.ghastmc.com status & latency.

use serde::Serialize;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
pub struct ServerPingResult {
    pub online: bool,
    pub host: String,
    pub players_online: i64,
    pub players_max: i64,
    pub ping_ms: u64,
    pub version_name: String,
}

fn write_varint(buf: &mut Vec<u8>, mut val: i32) {
    loop {
        let mut temp = (val & 0x7F) as u8;
        val = ((val as u32) >> 7) as i32;
        if val != 0 {
            temp |= 0x80;
        }
        buf.push(temp);
        if val == 0 {
            break;
        }
    }
}

fn read_varint<R: Read>(r: &mut R) -> std::io::Result<i32> {
    let mut num_read = 0u32;
    let mut result = 0i32;
    loop {
        let mut b = [0u8; 1];
        r.read_exact(&mut b)?;
        let value = (b[0] & 0x7F) as i32;
        result |= value << (7 * num_read);
        num_read += 1;
        if num_read > 5 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "varint too large",
            ));
        }
        if (b[0] & 0x80) == 0 {
            break;
        }
    }
    Ok(result)
}

fn parse_host_port(addr: &str) -> (String, u16) {
    let trimmed = addr.trim();
    if let Some((h, p)) = trimmed.rsplit_once(':')
        && let Ok(port) = p.parse::<u16>()
    {
        return (h.to_string(), port);
    }
    (trimmed.to_string(), 25565)
}

pub fn ping_minecraft_server(address: &str) -> ServerPingResult {
    let (host, port) = parse_host_port(if address.trim().is_empty() {
        "play.ghastmc.com"
    } else {
        address
    });
    let offline = ServerPingResult {
        online: false,
        host: host.clone(),
        players_online: 0,
        players_max: 0,
        ping_ms: 0,
        version_name: String::new(),
    };

    let Ok(mut addrs) = (host.as_str(), port).to_socket_addrs() else {
        return offline;
    };
    let Some(sock_addr) = addrs.find(|a| a.is_ipv4()).or_else(|| {
        (host.as_str(), port).to_socket_addrs().ok()?.next()
    }) else {
        return offline;
    };

    let t0 = Instant::now();
    let Ok(mut stream) = TcpStream::connect_timeout(&sock_addr, Duration::from_millis(2500)) else {
        return offline;
    };
    let connect_ms = t0.elapsed().as_millis() as u64;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(2500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(2500)));

    // 1) Handshake packet (ID 0x00, protocol 774 / 1.21.11, next state = 1 Status)
    let mut handshake_body = Vec::with_capacity(64);
    write_varint(&mut handshake_body, 0x00);
    write_varint(&mut handshake_body, 774);
    write_varint(&mut handshake_body, host.len() as i32);
    handshake_body.extend_from_slice(host.as_bytes());
    handshake_body.extend_from_slice(&port.to_be_bytes());
    write_varint(&mut handshake_body, 1);

    let mut frame = Vec::with_capacity(handshake_body.len() + 8);
    write_varint(&mut frame, handshake_body.len() as i32);
    frame.extend_from_slice(&handshake_body);
    // 2) Status Request packet (length 1, packet ID 0x00)
    frame.push(1);
    frame.push(0);

    let t_req = Instant::now();
    if stream.write_all(&frame).is_err() {
        return offline;
    }

    // 3) Read Status Response packet
    let Ok(pkt_len) = read_varint(&mut stream) else {
        return offline;
    };
    if pkt_len <= 0 || pkt_len > 262_144 {
        return offline;
    }
    let Ok(pkt_id) = read_varint(&mut stream) else {
        return offline;
    };
    if pkt_id != 0x00 {
        return offline;
    }
    let Ok(json_len) = read_varint(&mut stream) else {
        return offline;
    };
    if json_len <= 0 || json_len > 262_144 {
        return offline;
    }
    let mut json_buf = vec![0u8; json_len as usize];
    if stream.read_exact(&mut json_buf).is_err() {
        return offline;
    }
    let rtt_ms = t_req.elapsed().as_millis() as u64;
    let ping_ms = if rtt_ms > 0 { rtt_ms } else { connect_ms.max(1) };

    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&json_buf) else {
        return offline;
    };
    let players_online = val
        .get("players")
        .and_then(|p| p.get("online"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let players_max = val
        .get("players")
        .and_then(|p| p.get("max"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let version_name = val
        .get("version")
        .and_then(|v| v.get("name"))
        .and_then(|s| s.as_str())
        .unwrap_or("1.21.11")
        .to_string();

    ServerPingResult {
        online: true,
        host,
        players_online,
        players_max,
        ping_ms,
        version_name,
    }
}
