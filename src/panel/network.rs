//! Details of the current connections.

use std::{collections::HashMap, fs, process::Command, time::Instant};

use gpui::{Div, FontWeight, div, prelude::*, px};
use serde_json::Value;

use super::widgets;
use crate::sys;

/// Bytes received and sent so far, per interface.
type Counters = HashMap<String, (u64, u64)>;

#[derive(Default, Clone)]
pub struct Link {
    pub name: String,
    pub kind: &'static str,
    pub rows: Vec<(&'static str, String)>,
}

#[derive(Default, Clone)]
pub struct Info {
    /// In a virtual machine the real connection belongs to the host.
    pub virtual_machine: bool,
    pub links: Vec<Link>,
}

fn attribute(interface: &str, name: &str) -> String {
    fs::read_to_string(format!("/sys/class/net/{interface}/{name}"))
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn exists(interface: &str, name: &str) -> bool {
    fs::exists(format!("/sys/class/net/{interface}/{name}")).unwrap_or(false)
}

/// What sort of interface this is, or `None` for plumbing not worth showing.
fn kind(interface: &str) -> Option<&'static str> {
    if ["lo", "docker", "br-", "veth", "virbr"]
        .iter()
        .any(|prefix| interface.starts_with(prefix))
    {
        None
    } else if exists(interface, "wireless") {
        Some("Wi-Fi")
    } else if exists(interface, "tun_flags") || attribute(interface, "uevent").contains("wireguard")
    {
        Some("VPN")
    } else if exists(interface, "device") {
        Some("Wired")
    } else {
        Some("Virtual")
    }
}

/// Splits one line of `nmcli -t`, where the last field may contain escapes.
fn wifi_line(line: &str) -> Option<Vec<(&'static str, String)>> {
    let mut fields = line.splitn(5, ':');
    if fields.next()? != "yes" {
        return None;
    }
    let signal = fields.next()?;
    let frequency = fields.next()?;
    let security = fields.next()?;
    let ssid = fields.next()?.replace("\\:", ":").replace("\\\\", "\\");
    let security = if security.is_empty() {
        "Open"
    } else {
        security
    };
    Some(vec![
        ("Network", ssid),
        ("Signal", format!("{signal}%")),
        ("Band", frequency.to_string()),
        ("Security", security.to_string()),
    ])
}

fn wifi(interface: &str) -> Vec<(&'static str, String)> {
    let args = [
        "-t",
        "-f",
        "ACTIVE,SIGNAL,FREQ,SECURITY,SSID",
        "device",
        "wifi",
        "list",
        "ifname",
        interface,
        "--rescan",
        "no",
    ];
    sys::output("nmcli", &args)
        .unwrap_or_default()
        .lines()
        .find_map(wifi_line)
        .unwrap_or_default()
}

fn dns(interface: &str) -> String {
    let args = ["-g", "IP4.DNS", "device", "show", interface];
    let found = sys::output("nmcli", &args).unwrap_or_default();
    let found = found.trim().replace(" | ", ", ");
    if !found.is_empty() {
        return found;
    }
    fs::read_to_string("/etc/resolv.conf")
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.strip_prefix("nameserver "))
        .collect::<Vec<_>>()
        .join(", ")
}

fn rate(bytes_per_second: f32) -> String {
    match bytes_per_second {
        b if b >= 1e6 => format!("{:.1} MB/s", b / 1e6),
        b if b >= 1e3 => format!("{:.0} kB/s", b / 1e3),
        b => format!("{b:.0} B/s"),
    }
}

fn counters() -> Counters {
    let Ok(entries) = fs::read_dir("/sys/class/net") else {
        return Counters::new();
    };
    entries
        .flatten()
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let read = |file| attribute(&name, file).parse().unwrap_or(0);
            let bytes = (read("statistics/rx_bytes"), read("statistics/tx_bytes"));
            (name, bytes)
        })
        .collect()
}

fn ip(args: &[&str]) -> Value {
    sys::output("ip", args)
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The previous byte counters and when they were read, to measure speed against.
#[derive(Default)]
pub struct State(Option<(Counters, Instant)>);

pub fn read(previous: &mut State) -> Info {
    let now = counters();
    let before = previous
        .0
        .as_ref()
        .map(|(c, at)| (c, at.elapsed().as_secs_f32()));
    let addresses = ip(&["-j", "address"]);
    let routes = ip(&["-j", "route", "show", "default"]);

    let mut links = Vec::new();
    for interface in addresses.as_array().into_iter().flatten() {
        let name = interface["ifname"].as_str().unwrap_or_default();
        let up = interface["flags"]
            .as_array()
            .is_some_and(|flags| flags.iter().any(|f| f == "LOWER_UP"));
        let Some(kind) = kind(name).filter(|_| up) else {
            continue;
        };
        let mut rows = if kind == "Wi-Fi" {
            wifi(name)
        } else {
            Vec::new()
        };
        for address in interface["addr_info"].as_array().into_iter().flatten() {
            // Link-local addresses are of no use to anyone.
            if address["scope"] != "global" {
                continue;
            }
            let label = if address["family"] == "inet" {
                "IPv4"
            } else {
                "IPv6"
            };
            if let Some(ip) = address["local"].as_str() {
                rows.push((label, format!("{ip}/{}", address["prefixlen"])));
            }
        }
        let gateway = routes
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["dev"] == name)
            .and_then(|r| r["gateway"].as_str());
        if let Some(gateway) = gateway {
            rows.push(("Gateway", gateway.to_string()));
            rows.push(("DNS", dns(name)));
        }
        if let Ok(speed @ 1..) = attribute(name, "speed").parse::<i64>() {
            rows.push(("Link", format!("{speed} Mb/s")));
        }
        if let Some(mac) = interface["address"].as_str() {
            rows.push(("MAC", mac.to_string()));
        }
        if let Some((before, seconds)) = before
            && let (Some(old), Some(new)) = (before.get(name), now.get(name))
        {
            let per_second = |a: u64, b: u64| rate(b.saturating_sub(a) as f32 / seconds);
            rows.push(("Down", per_second(old.0, new.0)));
            rows.push(("Up", per_second(old.1, new.1)));
        }
        links.push(Link {
            name: name.to_string(),
            kind,
            rows,
        });
    }

    let virtual_machine = Command::new("systemd-detect-virt")
        .args(["--vm", "--quiet"])
        .status()
        .is_ok_and(|status| status.success());
    previous.0 = Some((now, Instant::now()));
    Info {
        virtual_machine,
        links,
    }
}

pub fn view(info: &Info) -> Div {
    let links = info.links.iter().map(|link| {
        div()
            .flex()
            .flex_col()
            .pb(px(6.))
            .child(
                div()
                    .h(px(22.))
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .child(format!("{} ({})", link.kind, link.name)),
            )
            .children(link.rows.iter().map(|(label, value)| {
                div()
                    .flex()
                    .min_h(px(19.))
                    .child(widgets::note(label).w(px(76.)).flex_shrink_0())
                    .child(div().flex_1().child(value.clone()))
            }))
    });
    widgets::column()
        .children(links)
        .when(info.links.is_empty(), |d| {
            d.child(widgets::note("Not connected"))
        })
        .when(info.virtual_machine, |d| {
            d.child(widgets::note(
                "Virtual machine: shares the host's connection",
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_active_wifi_network() {
        let rows = wifi_line("yes:72:5180 MHz:WPA2:Cafe\\: upstairs").unwrap();
        assert_eq!(rows[0], ("Network", "Cafe: upstairs".to_string()));
        assert_eq!(rows[1], ("Signal", "72%".to_string()));
        assert!(wifi_line("no:40:2412 MHz::Neighbor").is_none());
    }
}
