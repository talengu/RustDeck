use std::net::Ipv4Addr;

/// 返回本机局域网 IPv4：优先 `en*` 接口上的私有地址，避免选中 VPN/隧道。
#[cfg(target_os = "macos")]
pub fn lan_ip() -> Option<String> {
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) != 0 {
            return None;
        }

        let mut best: Option<(u32, Ipv4Addr)> = None;
        let mut cur = ifap;
        while !cur.is_null() {
            let ifa = &*cur;
            cur = ifa.ifa_next;
            if ifa.ifa_addr.is_null() {
                continue;
            }
            if (*ifa.ifa_addr).sa_family as i32 != libc::AF_INET {
                continue;
            }
            let flags = ifa.ifa_flags as u32;
            if flags & libc::IFF_UP as u32 == 0 || flags & libc::IFF_LOOPBACK as u32 != 0 {
                continue;
            }
            let name = std::ffi::CStr::from_ptr(ifa.ifa_name)
                .to_string_lossy()
                .to_string();
            if name.starts_with("utun")
                || name.starts_with("tun")
                || name.starts_with("tap")
                || name.starts_with("llw")
                || name.starts_with("awdl")
                || name.starts_with("bridge")
            {
                continue;
            }
            let sock = &*(ifa.ifa_addr as *const libc::sockaddr_in);
            let ip = Ipv4Addr::from(u32::from_be(sock.sin_addr.s_addr));
            let score = score(name.as_str(), ip);
            if score > 0 && best.as_ref().map_or(true, |(s, _)| score > *s) {
                best = Some((score, ip));
            }
        }
        libc::freeifaddrs(ifap);
        best.map(|(_, ip)| ip.to_string())
    }
}

#[cfg(target_os = "macos")]
fn score(name: &str, ip: Ipv4Addr) -> u32 {
    let octets = ip.octets();
    let private = if octets[0] == 192 && octets[1] == 168 {
        100
    } else if octets[0] == 10 {
        95
    } else if octets[0] == 172 && (16..=31).contains(&octets[1]) {
        90
    } else if octets[0] == 169 && octets[1] == 254 {
        10
    } else {
        return 0;
    };

    let interface_bonus = if name == "en0" {
        15
    } else if name.starts_with("en") {
        10
    } else {
        0
    };
    private + interface_bonus
}

#[cfg(not(target_os = "macos"))]
pub fn lan_ip() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        None
    } else {
        Some(ip.to_string())
    }
}
