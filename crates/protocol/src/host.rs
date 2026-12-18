//! The one syntax for a server's host name that every part of URG accepts (D347).
//!
//! A server is named by its host, with a port where it needs one, and nothing else: no scheme, user, path or space.
//! Share links, the accounts directory and sync targets all name servers this way, so they check it with the same
//! rules here. Hosts compare in lower case; [`normalize_host`] gives the form that is kept and compared.
//!
//! ```
//! use urg_protocol::host::{is_host, normalize_host};
//!
//! assert!(is_host("urg.example.org:8443"));
//! assert!(is_host("[fe80::1]"));
//! assert!(!is_host("example..org"));
//! assert_eq!(normalize_host(" URG.Example.org "), "urg.example.org");
//! ```

use std::net::Ipv6Addr;

/// The longest host name DNS allows, without a port.
pub const MAX_NAME_LENGTH: usize = 253;

/// The longest label, the part between two dots, that DNS allows.
pub const MAX_LABEL_LENGTH: usize = 63;

/// Whether `host` is a host name in lower case, with an optional port.
///
/// A name is labels of lower-case letters, digits and `-`, joined by `.`, where no label is empty, starts or ends
/// with `-` or is longer than [`MAX_LABEL_LENGTH`], and the whole is at most [`MAX_NAME_LENGTH`] long. An IPv6
/// address goes in brackets and must be one that the standard library reads, in lower case. A port is `:` and a
/// number from 1 to 65535.
pub fn is_host(host: &str) -> bool {
    let (name, port) = match host.rfind(':') {
        Some(colon) if !host.ends_with(']') => (&host[..colon], Some(&host[colon + 1..])),
        _ => (host, None),
    };
    let is_name = match name.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
        Some(inner) => !inner.contains(char::is_uppercase) && inner.parse::<Ipv6Addr>().is_ok(),
        None => {
            name.len() <= MAX_NAME_LENGTH
                && name.split('.').all(|label| {
                    !label.is_empty()
                        && label.len() <= MAX_LABEL_LENGTH
                        && !label.starts_with('-')
                        && !label.ends_with('-')
                        && label
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                })
        }
    };
    let is_port = port.is_none_or(|port| port.parse::<u16>().is_ok_and(|port| port > 0) && !port.starts_with('+'));
    is_name && is_port
}

/// The host in the form that is kept and compared: trimmed and in lower case.
pub fn normalize_host(host: &str) -> String {
    host.trim().to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_lower_case_names_with_optional_ports() {
        let longest_label = "a".repeat(MAX_LABEL_LENGTH);
        let longest_name = [longest_label.as_str(); 4].join(".")[..MAX_NAME_LENGTH].to_owned();
        for host in [
            "example.org",
            "a-b.example",
            "localhost",
            "example.org:443",
            "[::1]",
            "[fe80::1]:8080",
            "[::ffff:10.0.0.1]",
            "10.0.0.1",
            &longest_label,
            &longest_name,
        ] {
            assert!(is_host(host), "{host}");
        }
        let long_label = "a".repeat(MAX_LABEL_LENGTH + 1);
        let long_name = format!("{longest_name}a");
        for host in [
            "",
            "Example.org",
            "example.org:",
            "example.org:0",
            "example.org:70000",
            "example.org:+80",
            "https://example.org",
            "example.org/path",
            "user@example.org",
            "-example.org",
            "example-.org",
            "a.-b.org",
            "example..org",
            "example.org.",
            "[]",
            "[1:2]",
            "[:::]",
            "[FE80::1]",
            "[::1",
            "::1",
            "a:b:c",
            "exa mple.org",
            &long_label,
            &long_name,
        ] {
            assert!(!is_host(host), "{host}");
        }
        assert_eq!(normalize_host("  URG.Example.org "), "urg.example.org");
    }
}
