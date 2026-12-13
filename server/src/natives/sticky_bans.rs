//! DreamDaemon's permanent sticky rules. Literal commas separate associations
//! before URL decoding; a percent-encoded comma belongs to a single item.
use super::encoding::{url_decode, url_encode};
use crate::fast::HashMap;
use crate::world::ckey;
use std::net::{IpAddr, Ipv4Addr};

pub(super) struct Subject {
    pub account: String,
    display: String,
    pub address: Option<String>,
    device: Option<String>,
}

impl Subject {
    fn identifiers(&self) -> [Option<&str>; 3] {
        [
            Some(&self.account),
            self.address.as_deref(),
            self.device.as_deref(),
        ]
    }
    pub fn new(key: &str, address: &str, device: &str) -> Self {
        Self {
            account: ckey(key),
            display: key
                .chars()
                // Preserve the spelling of dmrun's Unicode account keys, too.
                // Dropping their letters could bind another browser account.
                .filter(|c| c.is_alphanumeric() || *c == '@')
                .collect(),
            address: address.parse::<IpAddr>().ok().map(|_| address.to_owned()),
            device: device_number(device),
        }
    }
}

fn device_number(text: &str) -> Option<String> {
    // The 32-bit daemon reads a decimal unsigned long (including a sign
    // and a decimal prefix), ignores zero and writes the canonical decimal.
    let trimmed = text.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let digits = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    let end = digits.bytes().take_while(u8::is_ascii_digit).count();
    if end == 0 {
        return None;
    }
    let id = match digits[..end].parse::<u32>() {
        Ok(n) if trimmed.starts_with('-') => n.wrapping_neg(),
        Ok(n) => n,
        Err(_) => u32::MAX,
    };
    (id != 0).then(|| id.to_string())
}

#[derive(Default)]
struct Associations {
    keys: Vec<String>,
    whitelist: Vec<String>,
    addresses: Vec<String>,
    devices: Vec<String>,
}

impl Associations {
    fn read(raw: &str) -> Option<Self> {
        let mut entries = Self::default();
        let mut sticky = false;
        for field in raw.split([';', '&']) {
            let Some((name, values)) = field.split_once('=') else {
                continue;
            };
            let items = values
                .split(',')
                .filter(|item| !item.is_empty())
                .map(url_decode);
            match name {
                "type" => sticky = values == "sticky",
                "keys" => entries.keys.extend(items),
                "whitelist" => entries.whitelist.extend(items),
                "IP" => entries.addresses.extend(items.filter_map(|item| {
                    item.split(',')
                        .next()?
                        .parse::<Ipv4Addr>()
                        .ok()
                        .map(|ip| ip.to_string())
                })),
                "computer_id" => entries
                    .devices
                    .extend(items.filter_map(|item| device_number(item.split(',').next()?))),
                _ => {}
            }
        }
        sticky.then_some(entries)
    }

    fn encode(&self, raw: &str) -> String {
        let mut lists = [
            (
                "keys",
                self.keys
                    .iter()
                    .map(|k| url_encode(k))
                    .collect::<Vec<_>>()
                    .join(","),
            ),
            ("IP", self.addresses.join(",")),
            ("computer_id", self.devices.join(",")),
        ];
        let mut fields = Vec::new();
        for field in raw.split([';', '&']).filter(|s| !s.is_empty()) {
            let name = field.split('=').next().unwrap();
            if let Some((_, value)) = lists.iter_mut().find(|(key, _)| *key == name) {
                if !value.is_empty() {
                    fields.push(format!("{name}={}", std::mem::take(value)));
                }
            } else {
                fields.push(field.to_owned());
            }
        }
        for (name, value) in lists {
            if !value.is_empty() {
                fields.push(format!("{name}={value}"));
            }
        }
        fields.join("&")
    }
}

// For overlapping sticky rows stock returns a rule for the final supplied
// identifier. Newly bound entries precede existing entries in that bucket.
// Ties use configuration order. A literal address rule takes precedence.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Priority {
    Key,
    Existing,
    Learned,
    LearnedKeyAndDevice,
    DirectAddress,
}

pub(super) struct Hit {
    pub priority: Priority,
    pub rewrite: Option<String>,
    pub learned: [Option<Priority>; 3],
}

// During the tick that learns an identifier its new associations precede the
// existing ones. After a tick, stock rebuilds those lists in config order.
// Only tie-break independently matched rows; this state cannot create a hit.
#[derive(Default)]
pub(super) struct TickOrder {
    pub tick: u64,
    hub: String,
    version: i64,
    ranks: [HashMap<String, HashMap<String, Priority>>; 3],
}

impl TickOrder {
    pub fn scope(&mut self, hub: &str, version: i64) {
        if self.hub != hub || self.version != version {
            self.ranks = Default::default();
            self.hub = hub.to_owned();
            self.version = version;
        }
    }

    pub fn remember(&mut self, name: &str, subject: &Subject, learned: [Option<Priority>; 3]) {
        for (i, (id, rank)) in subject.identifiers().into_iter().zip(learned).enumerate() {
            if let (Some(id), Some(rank)) = (id, rank) {
                self.ranks[i]
                    .entry(id.to_owned())
                    .or_default()
                    .insert(name.to_owned(), rank);
            }
        }
    }

    pub fn priority(&self, name: &str, subject: &Subject, hit: &Hit) -> Priority {
        for (i, id) in subject.identifiers().into_iter().enumerate().rev() {
            if let Some(id) = id {
                let prior = self.ranks[i].get(id).and_then(|m| m.get(name));
                return prior.copied().unwrap_or(Priority::Key).max(hit.priority);
            }
        }
        hit.priority
    }
}

pub(super) fn check(
    raw: &str,
    primary: bool,
    address_rule: bool,
    subject: &Subject,
) -> Option<Hit> {
    let direct = if address_rule {
        Priority::DirectAddress
    } else {
        Priority::Key
    };
    let Some(mut entries) = Associations::read(raw) else {
        return (primary || address_rule).then_some(Hit {
            priority: direct,
            rewrite: None,
            learned: [None; 3],
        });
    };
    if !subject.account.is_empty() && entries.whitelist.iter().any(|s| ckey(s) == subject.account) {
        return address_rule.then_some(Hit {
            priority: direct,
            rewrite: None,
            learned: [None; 3],
        });
    }
    let key = primary
        || (!subject.account.is_empty() && entries.keys.iter().any(|s| ckey(s) == subject.account));
    let ipv4 = subject
        .address
        .as_ref()
        .filter(|s| !s.contains(':') && s.as_str() != "127.0.0.1" && s.as_str() != "0.0.0.0");
    let ip = ipv4.is_some_and(|s| entries.addresses.contains(s));
    let device = subject
        .device
        .as_ref()
        .is_some_and(|s| entries.devices.contains(s));
    if !key && !ip && !device {
        return address_rule.then_some(Hit {
            priority: direct,
            rewrite: None,
            learned: [None; 3],
        });
    }
    let add_key = !key && !subject.display.is_empty();
    let add_ip = ipv4.filter(|_| !ip);
    let add_device = subject.device.as_ref().filter(|_| !device);
    let new_device_rank = if add_key {
        Priority::LearnedKeyAndDevice
    } else {
        Priority::Learned
    };
    let priority = if address_rule {
        Priority::DirectAddress
    } else if add_device.is_some() {
        new_device_rank
    } else if subject.device.is_none() && add_ip.is_some() {
        Priority::Learned
    } else if device || ip {
        Priority::Existing
    } else {
        Priority::Key
    };
    if add_key {
        entries.keys.push(subject.display.clone());
    }
    if let Some(ip) = add_ip {
        entries.addresses.push(ip.clone());
    }
    if let Some(id) = add_device {
        entries.devices.push(id.clone());
    }
    let changed = add_key || add_ip.is_some() || add_device.is_some();
    Some(Hit {
        priority,
        rewrite: changed.then(|| entries.encode(raw)),
        learned: [
            add_key.then_some(Priority::Learned),
            add_ip.map(|_| Priority::Learned),
            add_device.map(|_| new_device_rank),
        ],
    })
}
