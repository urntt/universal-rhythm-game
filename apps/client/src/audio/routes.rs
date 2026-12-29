//! Desktop output selection. Only a key derived from the host and endpoint ID can cross into settings.

use std::fmt;

use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait};
use serde::{Deserialize, Serialize};
use urg_audio::devices::{self, Settings};

/// A local, opaque output preference. Labels are for display only and are never matched or persisted.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct OutputKey([u8; 64]);

impl OutputKey {
    /// Use a host-qualified stable identifier, never a friendly device name or list index.
    pub fn from_identifier(id: &str) -> Self {
        let hash = urg_urc::source::sha256_hex(id.as_bytes());
        let mut key = [0; 64];
        key.copy_from_slice(hash.as_bytes());
        Self(key)
    }
}

impl fmt::Debug for OutputKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OutputKey(..)")
    }
}

impl TryFrom<String> for OutputKey {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        const INVALID: &str = "invalid local output key";
        if !value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(INVALID);
        }
        Ok(Self(value.as_bytes().try_into().map_err(|_| INVALID)?))
    }
}

impl From<OutputKey> for String {
    fn from(key: OutputKey) -> Self {
        key.0.into_iter().map(char::from).collect()
    }
}

/// Local display information for a connected output. Do not include in reports or portable backups.
#[derive(Clone)]
pub struct Endpoint {
    /// Only endpoints with a stable key can be pinned. An unidentified default is still usable.
    pub key: Option<OutputKey>,
    /// Single-line label for the device picker. This may contain personal information.
    pub name: String,
    /// The default at enumeration time. Opening a stream queries the system again.
    pub is_default: bool,
}

impl Endpoint {
    fn describe(device: &cpal::Device, is_default: bool) -> Self {
        let key = device.id().ok().map(|id| OutputKey::from_identifier(&id.to_string()));
        let name = device.description().map(|d| label(d.name())).unwrap_or_default();
        Self { key, name, is_default }
    }
}

fn label(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(128)
        .collect()
}

// Keeping the system handle distinct matters for backends where the default follows route
// changes, but an explicitly selected instance of that very same endpoint must stay pinned.
struct Inventory<D> {
    system: Option<(Endpoint, D)>,
    devices: Vec<(Endpoint, D)>,
}

impl<D> Inventory<D> {
    fn new(system: Option<(Endpoint, D)>, devices: impl IntoIterator<Item = (Endpoint, D)>) -> Self {
        let default = system.as_ref().and_then(|(info, _)| info.key);
        let mut unique = std::collections::BTreeSet::new();
        let devices = devices
            .into_iter()
            .filter_map(|(mut info, device)| {
                let key = info.key?;
                info.is_default = Some(key) == default;
                unique.insert(key).then_some((info, device))
            })
            .collect();
        Self { system, devices }
    }

    fn list(self) -> Vec<Endpoint> {
        let mut choices: Vec<_> = self.devices.into_iter().map(|(info, _)| info).collect();
        if let Some((system, _)) = self.system
            && !choices.iter().any(|item| item.is_default)
        {
            choices.insert(0, system);
        }
        // Distinguish repeated labels without displaying identifiers. Keep the numbers stable
        // across enumeration order changes as long as the set of same-named devices is unchanged.
        let mut groups = std::collections::BTreeMap::<String, Vec<usize>>::new();
        for (index, item) in choices.iter().enumerate() {
            groups.entry(item.name.clone()).or_default().push(index);
        }
        for (name, mut group) in groups.into_iter().filter(|(_, group)| group.len() > 1) {
            group.sort_unstable_by_key(|index| choices[*index].key);
            for (n, index) in group.into_iter().enumerate() {
                choices[index].name = format!("#{}  {name}", n + 1);
            }
        }
        choices
    }

    fn select(self, preferred: Option<OutputKey>) -> Option<(Endpoint, D)> {
        let mut available = self.devices;
        if let Some((info, device)) = self.system {
            // Keep the explicit handle for a pinned default, and the dynamic one for fallback.
            if preferred.is_none() || preferred != info.key || !available.iter().any(|(i, _)| i.is_default) {
                available.retain(|(info, _)| !info.is_default);
                available.insert(0, (info, device));
            }
        }
        let outputs: Vec<_> = available
            .iter()
            .map(|(info, _)| {
                let id = info.key.map(String::from).unwrap_or_default();
                devices::Output::new(&id, info.is_default)
            })
            .collect();
        let settings = Settings {
            preferred: preferred.map(String::from),
            ..Settings::default()
        };
        let pick = devices::select(&settings, &outputs)?;
        let index = outputs.iter().position(|output| output.id == pick.id)?;
        Some(available.swap_remove(index))
    }
}

fn scan(list_all: bool) -> Result<Inventory<cpal::Device>> {
    let host = cpal::default_host();
    let system = host
        .default_output_device()
        .map(|device| (Endpoint::describe(&device, true), device));
    // The common playback path never probes other devices. Some hosts query formats on enumeration.
    if system.is_some() && !list_all {
        return Ok(Inventory::new(system, []));
    }
    let devices = host
        .output_devices()?
        .map(|device| (Endpoint::describe(&device, false), device));
    Ok(Inventory::new(system, devices))
}

/// Enumerate local playback endpoints without starting any stream. May block on the host.
///
/// # Errors
///
/// Returns a host error when output enumeration fails.
pub fn available_outputs() -> Result<Vec<Endpoint>> {
    Ok(scan(true)?.list())
}

/// Resolve the current playback route without opening a stream. May block on the host.
///
/// This uses the same fallback as playback. A missing key means the chosen device has no
/// stable identifier. Neither a successful query nor a matching key verifies the format.
///
/// # Errors
///
/// Returns an error if the host cannot supply a playback device.
pub fn resolve_output_key(preferred: Option<OutputKey>) -> Result<Option<OutputKey>> {
    resolve(preferred).map(|(endpoint, _)| endpoint.key)
}

pub(super) fn resolve(preferred: Option<OutputKey>) -> Result<(Endpoint, cpal::Device)> {
    let devices = match scan(preferred.is_some()) {
        Ok(devices) => devices,
        // Enumeration may fail independently of the default device. A missing pin still
        // produces the normal fallback warning, and calibration rejects this substitution.
        Err(error) if preferred.is_some() => scan(false).context(error)?,
        Err(error) => return Err(error),
    };
    devices.select(preferred).context("no output device")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(id: &str, name: &str, is_default: bool, handle: u8) -> (Endpoint, u8) {
        let key = (!id.is_empty()).then(|| OutputKey::from_identifier(id));
        (
            Endpoint {
                key,
                name: label(name),
                is_default,
            },
            handle,
        )
    }

    #[test]
    fn local_keys_round_trip_without_raw_ids_and_reject_arbitrary_text() -> Result<()> {
        let key = OutputKey::from_identifier("host:private-device");
        let encoded = serde_json::to_string(&key)?;
        assert!(!encoded.contains("private"));
        assert_eq!(encoded.len(), 66);
        assert_eq!(serde_json::from_str::<OutputKey>(&encoded)?, key);
        assert_ne!(key, OutputKey::from_identifier("other:private-device"));
        for invalid in [
            "a".repeat(63),
            "0".repeat(65),
            "G".repeat(64),
            "A".repeat(64),
            "private".into(),
        ] {
            assert!(OutputKey::try_from(invalid).is_err());
        }
        assert_eq!(label("  Headphones\r\nUSB \u{202e}B\0 "), "Headphones USB B");
        assert_eq!(label(&"声".repeat(500)).chars().count(), 128);
        Ok(())
    }

    #[test]
    fn a_pin_matches_by_id_across_reordering_rename_disconnect_and_reconnect() {
        let system = endpoint("a", "Same name", true, 0);
        let a = endpoint("a", "Same name", false, 1);
        let b = endpoint("b", "Same name", false, 2);
        let key = b.0.key;
        let choose = |devices, preferred| {
            Inventory::new(Some(system.clone()), devices)
                .select(preferred)
                .map(|(_, handle)| handle)
        };
        assert_eq!(choose(vec![a.clone(), b.clone()], key), Some(2));
        assert_eq!(choose(vec![a.clone()], key), Some(0));
        assert_eq!(
            choose(vec![endpoint("b", "New name", false, 3), a.clone()], key),
            Some(3)
        );
        assert_eq!(choose(vec![a.clone()], a.0.key), Some(1));
        assert_eq!(choose(vec![a.clone()], None), Some(0));
        let reordered = Inventory::new(Some(system.clone()), [b.clone(), a.clone()]).list();
        let entries = Inventory::new(Some(system), [a.clone(), a, b]).list();
        assert_ne!(entries[0].name, entries[1].name);
        assert_eq!(entries[0].name, reordered[1].name);
        assert_eq!(entries.len(), 2);
        assert!(entries[0].is_default && !entries[1].is_default);
    }

    #[test]
    #[ignore = "opens the host output in shared mode and sends only silence"]
    fn system_and_pinned_output_advance_the_clock_in_silence() -> Result<()> {
        use super::super::{Output, Plan};
        use anyhow::ensure;
        use std::time::{Duration, Instant};

        let outputs = available_outputs()?;
        let default = outputs
            .iter()
            .find(|info| info.is_default)
            .context("need a default output")?;
        let pin = default.key.context("need a stable default key")?;
        println!("{} outputs, including an identifiable default", outputs.len());
        for preferred in [None, Some(pin)] {
            let origin = Instant::now();
            let mut output = Output::open_on(origin, None, preferred)?;
            ensure!(output.endpoint().key == Some(pin), "actual route differs");
            let started = origin.elapsed().as_secs_f64();
            output.apply(Plan::calibration(started, 0.0)?, started)?;
            let limit = started + 5.0;
            let mut first = None;
            loop {
                output.check()?;
                let now = origin.elapsed().as_secs_f64();
                let at = output.audible_time(now);
                ensure!(at >= started && at <= now, "clock outside the live session");
                if output.delay().is_some() {
                    let first = *first.get_or_insert(at);
                    if at - first > 0.25 {
                        println!(
                            "pinned={}, rate={} Hz, advanced {:.3} s",
                            preferred.is_some(),
                            output.rate(),
                            at - first
                        );
                        break;
                    }
                }
                ensure!(now < limit, "no callback progress");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Ok(())
    }

    #[test]
    fn an_unidentified_default_still_works_and_no_default_uses_the_first_endpoint() {
        let unnamed = endpoint("", "", true, 7);
        let other = endpoint("b", "USB", false, 8);
        let missing = Some(OutputKey::from_identifier("missing"));
        assert_eq!(
            Inventory::new(Some(unnamed.clone()), []).select(missing).map(|p| p.1),
            Some(7)
        );
        assert_eq!(
            Inventory::new(None, [unnamed, other]).select(missing).map(|p| p.1),
            Some(8)
        );
        assert!(Inventory::<u8>::new(None, []).select(missing).is_none());
    }
}
