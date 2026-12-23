//! "Join game" and "View server info" in a friend's menu, after SteamInRust (MIT).
//! Steam tells where a friend plays (persona state: game server, lobby, rich presence "connect");
//! joining goes through the real Steam (a steam:// command after the hidden Steam starts), the
//! server info is Valve's server query (A2S_INFO over UDP), as Steam's server info window asks it.

use steam::steam_client::JoinInfo;
use std::net::{Ipv4Addr, UdpSocket};
use std::time::{Duration, Instant};

/// The Steam command that joins the friend: a lobby, a server or the game's own connect string.
pub fn join_url(appid: u32, friend: u64, j: &JoinInfo) -> Option<String> {
    if j.lobby != 0 {
        return Some(format!("steam://joinlobby/{appid}/{}/{friend}", j.lobby));
    }
    if j.server_ip != 0 && j.server_port != 0 {
        return Some(format!("steam://connect/{}:{}", Ipv4Addr::from(j.server_ip), j.server_port));
    }
    let c = j.connect.trim();
    if !c.is_empty() {
        // The game's own launch arguments ("+connect ..."): as Steam's "Join game" passes them.
        return Some(format!("steam://run/{appid}//{}", crate::util::urlencode(c)));
    }
    None
}

/// The address for the server query: the query port if the server has one, else the game port.
pub fn query_addr(j: &JoinInfo) -> Option<String> {
    if j.server_ip == 0 {
        return None;
    }
    let port = if j.query_port != 0 { j.query_port } else { j.server_port };
    (port != 0).then(|| format!("{}:{port}", Ipv4Addr::from(j.server_ip)))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ServerInfo {
    pub appid: u32,
    pub name: String,
    pub map: String,
    pub game: String,
    pub players: u8,
    pub max_players: u8,
    pub bots: u8,
    pub vac: bool,
    pub password: bool,
    pub ping_ms: u32,
}

const INFO: &[u8] = b"\xFF\xFF\xFF\xFFTSource Engine Query\0";

/// Ask a game server about itself (blocking: call it off the window's thread).
pub fn query(addr: &str) -> Result<ServerInfo, String> {
    let no_answer = || tr!("Сервер не ответил (он может не принимать такие запросы).", "The server did not answer (it may block such queries).").to_string();
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    socket.set_read_timeout(Some(Duration::from_secs(3))).map_err(|e| e.to_string())?;
    socket.connect(addr).map_err(|e| e.to_string())?;
    let mut start = Instant::now();
    socket.send(INFO).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 1400];
    let mut n = socket.recv(&mut buf).map_err(|_| no_answer())?;
    // Newer servers answer with a challenge first: repeat with it appended.
    if n >= 9 && buf[..4] == [0xFF; 4] && buf[4] == b'A' {
        let mut req = INFO.to_vec();
        req.extend_from_slice(&buf[5..9]);
        // The ping is one round trip, not both.
        start = Instant::now();
        socket.send(&req).map_err(|e| e.to_string())?;
        n = socket.recv(&mut buf).map_err(|_| no_answer())?;
    }
    let ping_ms = start.elapsed().as_millis() as u32;
    let mut info = parse(&buf[..n])?;
    info.ping_ms = ping_ms;
    Ok(info)
}

/// An A2S_INFO reply (header 0xFFFFFFFF 'I').
pub fn parse(b: &[u8]) -> Result<ServerInfo, String> {
    if b.len() < 6 || b[..4] != [0xFF; 4] || b[4] != b'I' {
        return Err(tr!("Непонятный ответ сервера", "Unexpected answer from the server").into());
    }
    let mut i = 6; // header + protocol byte
    let mut string = || -> String {
        let end = b[i..].iter().position(|c| *c == 0).map(|p| i + p).unwrap_or(b.len());
        let s = String::from_utf8_lossy(&b[i..end]).into_owned();
        i = (end + 1).min(b.len());
        s
    };
    let name = string();
    let map = string();
    let _folder = string();
    let game = string();
    let byte = |at: usize| b.get(at).copied().unwrap_or(0);
    // app id (2 bytes), players, max, bots, type, os, visibility, vac
    let at = i + 2;
    Ok(ServerInfo {
        appid: u32::from(byte(i)) | u32::from(byte(i + 1)) << 8,
        name,
        map,
        game,
        players: byte(at),
        max_players: byte(at + 1),
        bots: byte(at + 2),
        password: byte(at + 5) == 1,
        vac: byte(at + 6) == 1,
        ping_ms: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a2s_info() {
        let mut b = vec![0xFF, 0xFF, 0xFF, 0xFF, b'I', 17];
        for s in ["My Server", "rp_bangclaw", "garrysmod", "DarkRP"] {
            b.extend_from_slice(s.as_bytes());
            b.push(0);
        }
        b.extend_from_slice(&[0x04, 0x00, 37, 64, 2, b'd', b'w', 0, 1]);
        let i = parse(&b).unwrap();
        assert_eq!((i.name.as_str(), i.map.as_str(), i.game.as_str()), ("My Server", "rp_bangclaw", "DarkRP"));
        assert_eq!((i.players, i.max_players, i.bots, i.password, i.vac), (37, 64, 2, false, true));
        assert!(parse(b"garbage").is_err());
    }

    #[test]
    fn join_urls() {
        let lobby = JoinInfo { lobby: 109775240000000001, ..Default::default() };
        assert_eq!(join_url(550, 7, &lobby).as_deref(), Some("steam://joinlobby/550/109775240000000001/7"));
        let server = JoinInfo { server_ip: u32::from(Ipv4Addr::new(1, 2, 3, 4)), server_port: 27015, query_port: 27016, ..Default::default() };
        assert_eq!(join_url(10, 7, &server).as_deref(), Some("steam://connect/1.2.3.4:27015"));
        assert_eq!(query_addr(&server).as_deref(), Some("1.2.3.4:27016"));
        assert_eq!(join_url(10, 7, &JoinInfo::default()), None);
        assert!(join_url(10, 7, &JoinInfo { connect: "+connect 1.2.3.4".into(), ..Default::default() }).unwrap().starts_with("steam://run/10//"));
    }
}
