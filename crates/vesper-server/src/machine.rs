//! What the server tells Vesper Site Manager about its machine (`GET /api/v1/server/machine`):
//! the GPU it renders on (the renderer's adapter, read when the renderer started: no second GPU
//! device is made), the network interfaces and the ports it listens on, and the volumes
//! holding its folders. Linux and Windows.

use protocol::{GpuDetails, NetInterface, VolumeFolder, VolumeInfo};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

// ---- GPU -----------------------------------------------------------------------------------

/// The renderer's adapter (`None` until it runs) and video decoding.
pub fn gpu(adapter: Option<&render::AdapterSummary>) -> GpuDetails {
    let vram = adapter
        .filter(|a| !a.is_software && a.vendor != 0)
        .and_then(|a| vram(Path::new("/sys/class/drm"), a.vendor, a.device, &a.pci_bus));
    GpuDetails {
        name: adapter.map(|a| a.name.clone()),
        backend: adapter.map(|a| a.backend.clone()),
        device_type: adapter.map(|a| a.device_type.clone()),
        driver: adapter.map(|a| a.driver.clone()).filter(|d| !d.is_empty()),
        software: adapter.is_some_and(|a| a.is_software),
        vram_total: vram.map(|v| v.0),
        vram_used: vram.and_then(|v| v.1),
        video_decoder: media::hardware_decoder(),
        software_decode: media::decode_mode() == media::DecodeMode::Software,
    }
}

/// The video memory (in all, in use) of the renderer's adapter from the kernel's DRM cards
/// under `drm` (`/sys/class/drm/card*/device/{mem_info_vram_total,mem_info_vram_used}`: what
/// amdgpu reports; other drivers don't, and Windows has no such folder). The card is the one
/// at the adapter's PCI bus address `pci_bus` (`device/uevent`'s `PCI_SLOT_NAME`, else the
/// device folder's name); when the backend gave none, the one card of `vendor:device` (two
/// alike can't be told apart: none).
pub fn vram(drm: &Path, vendor: u32, device: u32, pci_bus: &str) -> Option<(u64, Option<u64>)> {
    let hex = |p: PathBuf| {
        let t = std::fs::read_to_string(p).ok()?;
        u32::from_str_radix(t.trim().trim_start_matches("0x"), 16).ok()
    };
    let num = |p: PathBuf| std::fs::read_to_string(p).ok()?.trim().parse::<u64>().ok();
    let bus_of = |dev: &Path| {
        std::fs::read_to_string(dev.join("uevent"))
            .ok()
            .and_then(|u| {
                u.lines().find_map(|l| {
                    l.strip_prefix("PCI_SLOT_NAME=")
                        .map(|v| v.trim().to_string())
                })
            })
            .or_else(|| {
                dev.canonicalize()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            })
    };
    let mut cards: Vec<PathBuf> = std::fs::read_dir(drm)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix("card"))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    cards.sort();
    let wanted = pci_bus.trim();
    let found: Vec<PathBuf> = cards
        .into_iter()
        .map(|card| card.join("device"))
        .filter(|dev| {
            if wanted.is_empty() {
                hex(dev.join("vendor")) == Some(vendor) && hex(dev.join("device")) == Some(device)
            } else {
                bus_of(dev).is_some_and(|b| b.eq_ignore_ascii_case(wanted))
            }
        })
        .collect();
    let [dev] = found.as_slice() else {
        return None;
    };
    num(dev.join("mem_info_vram_total")).map(|total| (total, num(dev.join("mem_info_vram_used"))))
}

// ---- network -------------------------------------------------------------------------------

/// One address of an interface, as the system lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IfAddress {
    /// The interface's name.
    pub name: String,
    /// The address.
    pub ip: IpAddr,
    /// The interface is up.
    pub up: bool,
    /// A point-to-point link (VPN tunnels).
    pub p2p: bool,
}

/// The machine's interface addresses (`if-addrs`: `getifaddrs` on Linux, the IP Helper API
/// on Windows); empty when the system won't say.
pub fn addresses() -> Vec<IfAddress> {
    match if_addrs::get_if_addrs() {
        Ok(list) => list
            .into_iter()
            .map(|i| IfAddress {
                up: i.is_oper_up(),
                p2p: i.is_p2p(),
                ip: i.ip(),
                name: i.name,
            })
            .collect(),
        Err(e) => {
            tracing::debug!("listing the network interfaces: {e}");
            Vec::new()
        }
    }
}

/// This machine's LAN addresses for the site's link (`site::SiteConfig::lan_hosts`): IPv4 on
/// interfaces that are up, neither loopback nor link-local, at most 2, in this order
/// ([`lan_ipv4_of`]): the address the default route leaves from, the other private ones, public
/// ones, and last the addresses of virtual adapters (containers, VMs, WSL/Hyper-V) and
/// point-to-point links (VPNs). Ordered first, then cut, so two virtual adapters never push
/// the real LAN address out.
pub fn lan_ipv4() -> Vec<String> {
    lan_ipv4_of(&addresses(), default_route_ipv4())
}

/// The IPv4 address this machine's default route leaves from: a UDP socket "connected" to a
/// documentation address (RFC 5737; nothing is sent) takes the address the system would route
/// it from. `None` without a default route.
pub fn default_route_ipv4() -> Option<std::net::Ipv4Addr> {
    let s = std::net::UdpSocket::bind((std::net::Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect((std::net::Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() => Some(ip),
        _ => None,
    }
}

/// An interface whose name says it is a virtual adapter: containers (docker, podman, CNI,
/// LXC), bridges and veths, VMs (libvirt, VirtualBox, VMware), WSL / Hyper-V switches
/// (Windows' "vEthernet (…)") and overlay VPNs (Tailscale, ZeroTier, WireGuard, tun/tap).
/// Machines of the site seldom reach such an address.
pub fn is_virtual_adapter(name: &str) -> bool {
    const PREFIXES: [&str; 20] = [
        "docker",
        "br-",
        "veth",
        "virbr",
        "vethernet",
        "vboxnet",
        "virtualbox",
        "vmnet",
        "vmware",
        "lxcbr",
        "lxdbr",
        "podman",
        "cni",
        "flannel",
        "tailscale",
        "zerotier",
        "zt",
        "wg",
        "tun",
        "tap",
    ];
    let n = name.trim().to_ascii_lowercase();
    PREFIXES.iter().any(|p| n.starts_with(p))
}

/// [`lan_ipv4`] of the interfaces `addrs`, `default` being the default route's address.
fn lan_ipv4_of(addrs: &[IfAddress], default: Option<std::net::Ipv4Addr>) -> Vec<String> {
    let mut v: Vec<(u8, std::net::Ipv4Addr)> = addrs
        .iter()
        .filter(|a| a.up)
        .filter_map(|a| match a.ip {
            IpAddr::V4(ip) => Some((a, ip)),
            IpAddr::V6(_) => None,
        })
        .filter(|(_, ip)| !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified())
        .map(|(a, ip)| {
            let aside = a.p2p || is_virtual_adapter(&a.name);
            // A default route through a VPN or a virtual adapter doesn't make its address the
            // LAN's.
            let rank = match (aside, ip.is_private()) {
                (false, _) if default == Some(ip) => 0,
                (false, true) => 1,
                (false, false) => 2,
                (true, true) => 3,
                (true, false) => 4,
            };
            (rank, ip)
        })
        .collect();
    v.sort();
    let mut seen = Vec::new();
    for (_, ip) in v {
        if !seen.contains(&ip) {
            seen.push(ip);
        }
    }
    seen.truncate(2);
    seen.into_iter().map(|ip| ip.to_string()).collect()
}

/// The interfaces of `addrs`, one each, in name order with loopback last. `mdns`: the server
/// announces itself, which it does on every interface that is up and neither loopback nor
/// point-to-point (the mDNS responder's own rule). IPv6 addresses are sorted global first.
pub fn interfaces(addrs: &[IfAddress], mdns: bool) -> Vec<NetInterface> {
    let mut out: Vec<NetInterface> = Vec::new();
    for a in addrs {
        let i = match out.iter().position(|i| i.name == a.name) {
            Some(i) => i,
            None => {
                out.push(NetInterface {
                    name: a.name.clone(),
                    up: false,
                    loopback: true,
                    ipv4: Vec::new(),
                    ipv6: Vec::new(),
                    mdns: false,
                });
                out.len() - 1
            }
        };
        let e = &mut out[i];
        e.up |= a.up;
        e.loopback &= a.ip.is_loopback();
        e.mdns |= mdns && a.up && !a.p2p && !a.ip.is_loopback();
        let text = a.ip.to_string();
        let list = if a.ip.is_ipv4() {
            &mut e.ipv4
        } else {
            &mut e.ipv6
        };
        if !list.contains(&text) {
            list.push(text);
        }
    }
    for e in &mut out {
        e.ipv4.sort_by_key(|a| a.parse::<IpAddr>().ok());
        // Global addresses first, then the link-local ones (`fe80::…`).
        e.ipv6.sort_by_key(|a| (a.starts_with("fe80:"), a.clone()));
    }
    out.sort_by(|a, b| (a.loopback, &a.name).cmp(&(b.loopback, &b.name)));
    out
}

// ---- storage -------------------------------------------------------------------------------

/// The volumes holding `folders` (`(what, path)`; folders that don't exist are left out), one
/// entry per volume in the order first met, each with the folders on it.
pub fn volumes(folders: &[(&str, PathBuf)]) -> Vec<VolumeInfo> {
    #[cfg(target_os = "linux")]
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let mut out: Vec<(String, VolumeInfo)> = Vec::new();
    for (what, path) in folders {
        let Ok(real) = std::fs::canonicalize(path) else {
            continue;
        };
        let Ok(space) = vesper_codex::disk::space(&real) else {
            continue;
        };
        #[cfg(target_os = "linux")]
        let (key, mount, fs) = {
            use std::os::unix::fs::MetadataExt;
            let dev = std::fs::metadata(&real).map(|m| m.dev()).unwrap_or(0);
            let m = mount_of(&mounts, &real);
            (
                format!("dev:{dev}"),
                m.as_ref().map(|m| m.0.clone()),
                m.map(|m| m.1),
            )
        };
        #[cfg(all(unix, not(target_os = "linux")))]
        let (key, mount, fs): (String, Option<String>, Option<String>) = {
            use std::os::unix::fs::MetadataExt;
            let dev = std::fs::metadata(&real).map(|m| m.dev()).unwrap_or(0);
            (format!("dev:{dev}"), None, None)
        };
        #[cfg(windows)]
        let (key, mount, fs): (String, Option<String>, Option<String>) = {
            let root = windows_root(&real.to_string_lossy());
            (
                root.clone()
                    .unwrap_or_else(|| real.to_string_lossy().into()),
                root,
                None,
            )
        };
        let folder = VolumeFolder {
            what: (*what).to_string(),
            path: path.display().to_string(),
        };
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.folders.push(folder),
            None => out.push((
                key,
                VolumeInfo {
                    mount,
                    filesystem: fs,
                    total: space.total,
                    available: space.available,
                    folders: vec![folder],
                },
            )),
        }
    }
    out.into_iter().map(|(_, v)| v).collect()
}

/// The mount point and filesystem type of `path` (canonical) from `/proc/self/mountinfo`'s
/// text: the mount with the longest mount point `path` is in (a later mount over the same
/// point wins). Mount points escape spaces and the like as octal (`\040`).
pub fn mount_of(mountinfo: &str, path: &Path) -> Option<(String, String)> {
    let mut best: Option<(String, String)> = None;
    for line in mountinfo.lines() {
        // `id parent major:minor root mountpoint options [optional…] - fstype source super`
        let mut f = line.split(' ');
        let Some(point) = f.nth(4) else { continue };
        let point = unescape(point);
        let Some(fs) = line.split(" - ").nth(1).and_then(|r| r.split(' ').next()) else {
            continue;
        };
        if !path.starts_with(&point) {
            continue;
        }
        if best.as_ref().is_none_or(|(b, _)| {
            Path::new(&point).components().count() >= Path::new(b).components().count()
        }) {
            best = Some((point, fs.to_string()));
        }
    }
    best
}

/// `\040`-style octal escapes undone.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c))
        {
            out.push((b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0'));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The volume root of a Windows path (`C:\`, `\\server\share\`), from its text: plain
/// (`C:\Data`), verbatim (`\\?\C:\Data`, as `canonicalize` gives) or UNC (`\\server\share\x`,
/// `\\?\UNC\server\share\x`).
pub fn windows_root(path: &str) -> Option<String> {
    let p = path.replace('/', "\\");
    if let Some(rest) = p.strip_prefix(r"\\?\UNC\").or_else(|| {
        p.strip_prefix(r"\\")
            .filter(|r| !r.starts_with("?\\") && !r.starts_with(".\\"))
    }) {
        let mut parts = rest.split('\\').filter(|s| !s.is_empty());
        let (server, share) = (parts.next()?, parts.next()?);
        return Some(format!(r"\\{server}\{share}\"));
    }
    let rest = p
        .strip_prefix(r"\\?\")
        .or_else(|| p.strip_prefix(r"\\.\"))
        .unwrap_or(&p);
    let b = rest.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
        .then(|| format!("{}:\\", (b[0] as char).to_ascii_uppercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(name: &str, ip: &str, up: bool) -> IfAddress {
        IfAddress {
            name: name.into(),
            ip: ip.parse().unwrap(),
            up,
            p2p: false,
        }
    }

    #[test]
    fn lan_addresses_for_the_link() {
        let mut tun = a("tun0", "10.8.0.2", true);
        tun.p2p = true;
        let list = vec![
            a("lo", "127.0.0.1", true),
            a("eth1", "198.51.100.20", true),
            a("eth0", "192.168.1.10", true),
            a("eth0", "fe80::1", true),
            a("eth2", "169.254.3.4", true),
            a("eth3", "10.0.0.5", false),
            tun,
        ];
        assert_eq!(
            lan_ipv4_of(&list, None),
            vec!["192.168.1.10", "198.51.100.20"]
        );
        assert!(lan_ipv4_of(&[a("lo", "127.0.0.1", true)], None).is_empty());
    }

    /// Bug run 3 (W3-5): virtual adapters with lower private addresses sorted before the LAN
    /// and two of them pushed it out.
    #[test]
    fn virtual_adapters_never_push_the_lan_address_out() {
        let list = vec![
            a("vEthernet (WSL)", "172.25.16.1", true),
            a("docker0", "172.17.0.1", true),
            a("br-5f2c9e", "172.18.0.1", true),
            a("Wi-Fi", "192.168.1.10", true),
        ];
        let default = Some("192.168.1.10".parse().unwrap());
        assert_eq!(
            lan_ipv4_of(&list, default),
            vec!["192.168.1.10", "172.17.0.1"]
        );
        // The same without a default route: the real adapter still comes first.
        assert_eq!(lan_ipv4_of(&list, None), vec!["192.168.1.10", "172.17.0.1"]);
        // Only virtual adapters: they are what there is.
        assert_eq!(
            lan_ipv4_of(&list[..2], None),
            vec!["172.17.0.1", "172.25.16.1"]
        );
    }

    #[test]
    fn the_default_routes_address_comes_first_unless_it_is_a_vpns() {
        let list = vec![
            a("eth0", "10.0.0.5", true),
            a("eth1", "192.168.1.20", true),
            a("virbr0", "192.168.122.1", true),
        ];
        assert_eq!(
            lan_ipv4_of(&list, Some("192.168.1.20".parse().unwrap())),
            vec!["192.168.1.20", "10.0.0.5"]
        );
        // A full-tunnel VPN carries the default route: its address goes last all the same.
        let mut wg = a("wg0", "10.66.0.2", true);
        wg.p2p = true;
        let list = vec![wg, a("eth0", "192.168.1.20", true)];
        assert_eq!(
            lan_ipv4_of(&list, Some("10.66.0.2".parse().unwrap())),
            vec!["192.168.1.20", "10.66.0.2"]
        );
    }

    #[test]
    fn virtual_adapters_are_told_by_their_names() {
        for v in [
            "docker0",
            "br-0a1b2c3d4e5f",
            "veth1234567",
            "virbr0",
            "vEthernet (WSL)",
            "vEthernet (Default Switch)",
            "VirtualBox Host-Only Network",
            "vboxnet0",
            "VMware Network Adapter VMnet8",
            "tailscale0",
            "wg0",
            "tun0",
        ] {
            assert!(is_virtual_adapter(v), "{v}");
        }
        for real in [
            "eth0",
            "enp3s0",
            "eno1",
            "wlp2s0",
            "wlan0",
            "Ethernet",
            "Ethernet 2",
            "Wi-Fi",
        ] {
            assert!(!is_virtual_adapter(real), "{real}");
        }
    }

    #[test]
    fn interfaces_are_grouped_by_name_with_their_addresses() {
        let mut tun = a("tun0", "198.51.100.7", true);
        tun.p2p = true;
        let list = vec![
            a("lo", "127.0.0.1", true),
            a("eth0", "192.0.2.10", true),
            a("eth0", "fe80::1", true),
            a("eth0", "2001:db8::10", true),
            a("lo", "::1", true),
            a("wlan0", "192.0.2.77", false),
            tun,
            a("eth0", "192.0.2.10", true),
        ];
        let got = interfaces(&list, true);
        let names: Vec<&str> = got.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["eth0", "tun0", "wlan0", "lo"], "loopback last");
        let eth = &got[0];
        assert_eq!(eth.ipv4, ["192.0.2.10"], "once");
        assert_eq!(eth.ipv6, ["2001:db8::10", "fe80::1"], "global first");
        assert!(eth.up && eth.mdns && !eth.loopback);
        assert!(!got[1].mdns, "a point-to-point link isn't announced on");
        assert!(!got[2].up && !got[2].mdns, "down");
        assert!(got[3].loopback && !got[3].mdns);
        assert_eq!(got[3].ipv6, ["::1"]);
        // Without mDNS, none is.
        assert!(interfaces(&list, false).iter().all(|i| !i.mdns));
    }

    #[test]
    fn the_mount_of_a_path_is_the_longest_mount_point_holding_it() {
        let info = "\
22 1 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
23 22 0:21 / /proc rw,nosuid shared:12 - proc proc rw
40 22 259:3 / /srv rw,relatime shared:30 - xfs /dev/nvme0n1p3 rw
41 40 8:17 / /srv/media\\040disk rw,relatime shared:31 - btrfs /dev/sdb1 rw,space_cache
42 22 0:45 / /srvx rw - tmpfs tmpfs rw
";
        let m = |p: &str| mount_of(info, Path::new(p));
        assert_eq!(m("/srv/vesper/data"), Some(("/srv".into(), "xfs".into())));
        assert_eq!(
            m("/srv/media disk/codex"),
            Some(("/srv/media disk".into(), "btrfs".into())),
            "octal escapes"
        );
        assert_eq!(m("/srvx/a"), Some(("/srvx".into(), "tmpfs".into())));
        assert_eq!(m("/var/lib/vesper"), Some(("/".into(), "ext4".into())));
        assert_eq!(m("/srv"), Some(("/srv".into(), "xfs".into())));
        assert_eq!(mount_of("", Path::new("/a")), None);
        assert_eq!(mount_of("garbage\n", Path::new("/a")), None);
    }

    #[test]
    fn windows_volume_roots() {
        for (p, want) in [
            (r"C:\ProgramData\Vesper", Some(r"C:\")),
            (r"\\?\d:\Media\Codex", Some(r"D:\")),
            (r"\\?\UNC\nas\share\vesper", Some(r"\\nas\share\")),
            (r"\\nas\share\vesper\media", Some(r"\\nas\share\")),
            ("E:/Media", Some(r"E:\")),
            ("relative", None),
            (r"\\nas", None),
        ] {
            assert_eq!(windows_root(p).as_deref(), want, "{p}");
        }
    }

    #[test]
    fn folders_on_one_volume_are_one_entry() {
        let d = std::env::temp_dir().join(format!("vesper-volumes-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(d.join("codex")).unwrap();
        let v = volumes(&[
            ("data", d.clone()),
            ("codex", d.join("codex")),
            ("media", d.join("missing")),
        ]);
        assert_eq!(v.len(), 1, "{v:?}");
        let whats: Vec<&str> = v[0].folders.iter().map(|f| f.what.as_str()).collect();
        assert_eq!(whats, ["data", "codex"], "a missing folder is left out");
        assert!(v[0].total > 0 && v[0].available <= v[0].total);
        #[cfg(target_os = "linux")]
        assert!(v[0].mount.is_some() && v[0].filesystem.is_some(), "{v:?}");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn vram_from_the_drm_card_of_the_adapter() {
        let d = std::env::temp_dir().join(format!("vesper-drm-{}", uuid::Uuid::new_v4()));
        let card =
            |name: &str, bus: &str, vendor: &str, device: &str, vram: Option<(&str, &str)>| {
                let dev = d.join(name).join("device");
                std::fs::create_dir_all(&dev).unwrap();
                std::fs::write(dev.join("vendor"), format!("{vendor}\n")).unwrap();
                std::fs::write(dev.join("device"), format!("{device}\n")).unwrap();
                std::fs::write(
                    dev.join("uevent"),
                    format!("DRIVER=amdgpu\nPCI_SLOT_NAME={bus}\n"),
                )
                .unwrap();
                if let Some((t, u)) = vram {
                    std::fs::write(dev.join("mem_info_vram_total"), format!("{t}\n")).unwrap();
                    std::fs::write(dev.join("mem_info_vram_used"), format!("{u}\n")).unwrap();
                }
            };
        card("card0", "0000:00:02.0", "0x8086", "0x46a6", None);
        card(
            "card1",
            "0000:03:00.0",
            "0x1002",
            "0x73ff",
            Some(("8573157376", "1048576000")),
        );
        // A connector's folder (`card1-DP-1`) is no card.
        std::fs::create_dir_all(d.join("card1-DP-1")).unwrap();
        // By the adapter's bus address; without one, the one card of that device.
        assert_eq!(
            vram(&d, 0x1002, 0x73ff, "0000:03:00.0"),
            Some((8_573_157_376, Some(1_048_576_000)))
        );
        assert_eq!(
            vram(&d, 0x1002, 0x73ff, ""),
            Some((8_573_157_376, Some(1_048_576_000)))
        );
        assert_eq!(
            vram(&d, 0x8086, 0x46a6, "0000:00:02.0"),
            None,
            "no VRAM figures"
        );
        assert_eq!(vram(&d, 0x10de, 0x2786, ""), None, "not here");
        assert_eq!(vram(&d.join("nothing"), 0x1002, 0x73ff, ""), None);
        // Two cards alike: the bus address tells them apart; without it, neither.
        card(
            "card2",
            "0000:04:00.0",
            "0x1002",
            "0x73ff",
            Some(("17146314752", "0")),
        );
        assert_eq!(
            vram(&d, 0x1002, 0x73ff, "0000:04:00.0"),
            Some((17_146_314_752, Some(0)))
        );
        assert_eq!(vram(&d, 0x1002, 0x73ff, ""), None);
        std::fs::remove_dir_all(&d).ok();
    }
}
