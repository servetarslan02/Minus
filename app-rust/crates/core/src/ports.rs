//! Loopback portları: açık mı, kim tutuyor, boş olan hangisi.

use std::{
    collections::HashMap,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream},
    sync::{LazyLock, Mutex, PoisonError},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
        TCP_TABLE_OWNER_PID_LISTENER,
    },
    Networking::WinSock::{AF_INET, AF_INET6},
};

const PROBE_TIMEOUT: Duration = Duration::from_millis(15);
const PROBE_TTL: Duration = Duration::from_millis(400);

static PROBES: LazyLock<Mutex<HashMap<u16, (bool, Instant)>>> = LazyLock::new(Mutex::default);

/// Portta dinleyen var mı? Sonuç 400 ms saklanır; durum yoklaması sıcak yollarda bedava kalır.
pub fn port_open(port: u16) -> bool {
    let cached = PROBES.lock().unwrap_or_else(PoisonError::into_inner).get(&port).copied();
    match cached {
        Some((open, at)) if at.elapsed() < PROBE_TTL => open,
        _ => port_open_uncached(port),
    }
}

pub fn port_open_uncached(port: u16) -> bool {
    let open = [SocketAddr::from((Ipv4Addr::LOCALHOST, port)), SocketAddr::from((Ipv6Addr::LOCALHOST, port))]
        .iter()
        .any(|addr| TcpStream::connect_timeout(addr, PROBE_TIMEOUT).is_ok());
    PROBES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(port, (open, Instant::now()));
    open
}

pub fn invalidate_port_cache(port: u16) {
    PROBES.lock().unwrap_or_else(PoisonError::into_inner).remove(&port);
}

/// Tarayıcıların güvenlik nedeniyle bağlanmayı reddettiği portlar (Fetch standardı, "bad port").
pub fn is_browser_restricted_port(port: u16) -> bool {
    matches!(
        port,
        1 | 7 | 9 | 11 | 13 | 15 | 17 | 19 | 20 | 21 | 22 | 23 | 25 | 37 | 42 | 43 | 53 | 69 | 77
            | 79 | 87 | 95 | 101..=104 | 109..=111 | 113 | 115 | 117 | 119 | 123 | 135 | 137
            | 139 | 143 | 161 | 179 | 389 | 427 | 465 | 512..=515 | 526 | 530..=532 | 540
            | 548 | 554 | 556 | 563 | 587 | 601 | 636 | 989 | 990 | 993 | 995 | 1719 | 1720
            | 1723 | 2049 | 3659 | 4045 | 5060 | 5061 | 6000 | 6566 | 6665..=6669 | 6697
            | 10080
    )
}

fn is_free(port: u16) -> bool {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
        && match TcpListener::bind((Ipv6Addr::LOCALHOST, port)) {
            Ok(_) => true,
            // IPv6 kapalı bir makinede yalnızca IPv4 sonucu geçerlidir.
            Err(e) => !matches!(
                e.kind(),
                std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied
            ),
        }
}

/// `preferred` portundan başlayıp `span` aday içinde boş ve tarayıcının açabildiği ilk portu bulur.
pub fn find_available_port(preferred: u16, span: u16) -> Option<u16> {
    (0..span.max(1))
        .map_while(|offset| preferred.checked_add(offset))
        .find(|&port| port >= 1024 && !is_browser_restricted_port(port) && is_free(port))
}

/// Portu dinleyen sürecin kimliği (IPv4 ve IPv6).
pub fn pid_listening_on(port: u16) -> Option<u32> {
    listeners::<MIB_TCPROW_OWNER_PID>(AF_INET.0.into())
        .iter()
        .map(|r| (r.dwLocalPort, r.dwOwningPid))
        .chain(
            listeners::<MIB_TCP6ROW_OWNER_PID>(AF_INET6.0.into())
                .iter()
                .map(|r| (r.dwLocalPort, r.dwOwningPid)),
        )
        // Port, 32 bitlik alanın alt 16 bitinde ağ bayt sırasıyla durur.
        .find(|&(raw, pid)| u16::from_be(raw as u16) == port && pid != 0)
        .map(|(_, pid)| pid)
}

/// Dinleyen TCP soketleri tablosu. Tablo iki çağrı arasında büyüyebildiği için boyut yeniden sorulur.
fn listeners<Row: Copy>(family: u32) -> Vec<Row> {
    let mut bytes = 0u32;
    // `u64` tampon, satır yapılarının hizalamasını karşılar.
    let mut buf: Vec<u64> = Vec::new();
    for _ in 0..5 {
        let table = (!buf.is_empty()).then(|| buf.as_mut_ptr().cast());
        // SAFETY: `bytes`, verilen tamponun gerçek boyutudur; tampon yokken 0'dır.
        let rc = unsafe {
            GetExtendedTcpTable(table, &mut bytes, false, family, TCP_TABLE_OWNER_PID_LISTENER, 0)
        };
        if rc == ERROR_INSUFFICIENT_BUFFER.0 {
            buf = vec![0; (bytes as usize + 1024).div_ceil(8)];
            bytes = (buf.len() * 8) as u32;
            continue;
        }
        if rc != NO_ERROR.0 || buf.is_empty() {
            break;
        }
        let base = buf.as_ptr().cast::<u8>();
        // SAFETY: çağrı başarılı; tablo bir `u32` satır sayısı ve ardından bitişik satırlardır.
        // Satır sayısı tamponun taşıyabileceğiyle sınırlanır.
        return unsafe {
            let fits = (buf.len() * 8 - 4) / size_of::<Row>();
            let count = (base.cast::<u32>().read() as usize).min(fits);
            let rows = base.add(4).cast::<Row>();
            (0..count).map(|i| rows.add(i).read_unaligned()).collect()
        };
    }
    Vec::new()
}

/// Minus arayüzünün istenen portu.
pub fn web_port() -> u16 {
    env_port("MINUS_WEB_PORT", 8765)
}

pub fn llama_port() -> u16 {
    env_port("MINUS_LLAMA_PORT", 18081)
}

/// Strata'nın API ve motor portu.
pub fn strata_port() -> u16 {
    env_port("MINUS_STRATA_PORT", 47831)
}

/// Port Minus'un kendi servislerinden birine mi ait? Gömülü tarayıcı ve dış köprüler bunlara bağlanamaz.
pub fn is_minus_port(port: u16) -> bool {
    // Varsayılanlar: arayüz, llama, ses tanıma, seslendirme, gömme, Strata uygulaması, Strata, tarayıcı denetimi.
    const DEFAULTS: [u16; 8] = [8765, 18081, 18082, 18083, 18084, 18500, 47831, 9222];
    DEFAULTS.contains(&port) || [web_port(), llama_port(), strata_port()].contains(&port)
}

fn parse_port(raw: &str) -> Option<u16> {
    raw.trim().parse().ok().filter(|&port| port != 0)
}

fn env_port(key: &str, default: u16) -> u16 {
    std::env::var(key).ok().and_then(|raw| parse_port(&raw)).unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_free_browser_safe_port() {
        assert!(is_browser_restricted_port(6000));
        assert!(!is_browser_restricted_port(8765));
        let port = find_available_port(19850, 20).unwrap();
        assert!((19850..19870).contains(&port));
        assert_eq!(find_available_port(10, 5), None);
        let _ = find_available_port(u16::MAX, 10);
    }

    #[test]
    fn listener_is_open_owned_by_us_and_skipped_on_both_families() {
        for host in ["127.0.0.1", "::1"] {
            let Ok(listener) = TcpListener::bind((host, 0)) else { continue };
            let port = listener.local_addr().unwrap().port();
            assert!(port_open_uncached(port), "{host}");
            assert_eq!(pid_listening_on(port), Some(std::process::id()), "{host}");
            assert_ne!(find_available_port(port, 5), Some(port), "{host}");
            drop(listener);
            assert!(port_open(port), "sonuç saklanmalı");
            invalidate_port_cache(port);
            assert!(!port_open(port), "{host}");
            assert_eq!(pid_listening_on(port), None, "{host}");
        }
    }

    #[test]
    fn port_settings_reject_nonsense() {
        for bad in ["0", " 0 ", "-1", "65536", "abc", "", "   "] {
            assert_eq!(parse_port(bad), None, "{bad:?}");
        }
        assert_eq!(parse_port(" 65535 "), Some(65535));
        assert_eq!(env_port("MINUS_TEST_UNSET", 47831), 47831);
        assert!(is_minus_port(47831) && !is_minus_port(3000));
    }
}
