//! Bounded device selection. A successful choice stays at the front until it actually fails.

use std::collections::VecDeque;
use std::fmt;

use anyhow::{Context, Result};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use urg_platform::graphics::{PresentMode, VSync};
use wgpu::{Backends, DeviceType, Instance, InstanceDescriptor};

use crate::Language;
use crate::model::Settings;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[value(rename_all = "lower")]
pub enum Backend {
    #[default]
    Auto,
    Vulkan,
    Metal,
    D3d12,
    OpenGl,
}

impl Backend {
    const NATIVE: [Self; 4] = [Self::Vulkan, Self::Metal, Self::D3d12, Self::OpenGl];

    fn mask(self) -> Backends {
        match self {
            Self::Auto => Backends::all(),
            Self::Vulkan => Backends::VULKAN,
            Self::Metal => Backends::METAL,
            Self::D3d12 => Backends::DX12,
            Self::OpenGl => Backends::GL,
        }
    }

    pub fn label(self, language: Language) -> &'static str {
        match self {
            Self::Auto if language == Language::Chinese => "自动",
            Self::Auto => "Auto",
            Self::Vulkan => "Vulkan",
            Self::Metal => "Metal",
            Self::D3d12 => "D3D12",
            Self::OpenGl => "OpenGL",
        }
    }

    /// The choices offered in this build: automatic, then each interface it was built with.
    pub fn options() -> Vec<Self> {
        let mut options = vec![Self::Auto];
        options.extend(Self::available(Instance::enabled_backend_features()));
        options
    }

    fn available(enabled: Backends) -> impl Iterator<Item = Self> {
        Self::NATIVE.into_iter().filter(move |api| enabled.contains(api.mask()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Attempt {
    pub api: Backend,
    pub software: bool,
}

impl Attempt {
    pub fn instance(self) -> Instance {
        Instance::new(&InstanceDescriptor {
            backends: self.api.mask(),
            ..Default::default()
        })
    }

    pub fn check(self, kind: DeviceType) -> Result<()> {
        // request_adapter(false) may select a CPU renderer. Try the other native APIs before accepting it.
        if self.software != (kind == DeviceType::Cpu) {
            anyhow::bail!(Issue::Adapter);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Issue {
    Disabled,
    Surface,
    Adapter,
    Device,
    Configure,
    Interrupted,
    RepeatedLoss,
}

impl Issue {
    fn label(self, language: Language) -> &'static str {
        let (zh, en) = match self {
            Self::Disabled => ("此构建未包含该后端", "not in this build"),
            Self::Surface => ("无法创建窗口表面", "surface unavailable"),
            Self::Adapter => ("没有匹配的适配器", "no matching adapter"),
            Self::Device => ("设备或着色器初始化失败", "device or shader unavailable"),
            Self::Configure => ("窗口配置失败", "surface setup failed"),
            Self::Interrupted => ("画面中断，重建设备", "presentation interrupted, retrying"),
            Self::RepeatedLoss => ("重复中断", "repeated presentation failure"),
        };
        if language == Language::Chinese { zh } else { en }
    }
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label(Language::English))
    }
}

struct Device {
    class: DeviceType,
    texture_size: u32,
    modes: Vec<PresentMode>,
}

pub struct Selection {
    preferred: Backend,
    device: Option<Device>,
    pending: VecDeque<Attempt>,
    failures: Vec<(Attempt, Issue)>,
    pub software_only: bool,
}

impl Selection {
    pub fn new(preferred: Backend, software_only: bool) -> Self {
        Self::with_backends(preferred, software_only, Instance::enabled_backend_features())
    }

    fn with_backends(preferred: Backend, software_only: bool, enabled: Backends) -> Self {
        let mut apis: Vec<_> = Backend::available(enabled).collect();
        let mut failures = Vec::new();
        if preferred != Backend::Auto {
            if let Some(index) = apis.iter().position(|api| *api == preferred) {
                apis.remove(index);
                apis.insert(0, preferred);
            } else {
                failures.push((
                    Attempt {
                        api: preferred,
                        software: software_only,
                    },
                    Issue::Disabled,
                ));
            }
        }
        let mut pending = VecDeque::new();
        for software in [false, true] {
            if !software && software_only {
                continue;
            }
            pending.extend(apis.iter().map(|&api| Attempt { api, software }));
        }
        Self {
            preferred,
            device: None,
            pending,
            failures,
            software_only,
        }
    }

    pub(super) fn open<T>(&mut self, mut probe: impl FnMut(Attempt) -> Result<T>) -> Result<T> {
        let mut last = None;
        while let Some(&attempt) = self.pending.front() {
            match probe(attempt) {
                Ok(value) => return Ok(value),
                Err(error) => {
                    let reason = error.downcast_ref::<Issue>().copied().unwrap_or(Issue::Device);
                    self.reject(reason);
                    last = Some(error);
                }
            }
        }
        let error = last.unwrap_or_else(|| anyhow::anyhow!("no supported graphics API"));
        Err(error).context("no graphics backend could initialize")
    }

    fn reject(&mut self, reason: Issue) {
        if let Some(attempt) = self.pending.pop_front() {
            self.failures.push((attempt, reason));
        }
    }

    pub fn interrupt(&mut self) {
        self.device = None;
        if let Some(&attempt) = self.pending.front() {
            // A device reset can leave the API itself healthy. Recreate once even on a single-API host.
            // A second loss on the same candidate must advance the queue, including after a successful frame.
            let interruption = (attempt, Issue::Interrupted);
            if self.failures.last() == Some(&interruption) {
                self.reject(Issue::RepeatedLoss);
            } else {
                self.failures.push(interruption);
            }
        }
    }

    pub fn preferred(&self) -> Backend {
        self.preferred
    }

    pub fn current(&self) -> Option<Backend> {
        self.pending.front().map(|choice| choice.api)
    }

    pub(super) fn record(&mut self, class: DeviceType, texture_size: u32, supported: &[PresentMode]) {
        self.device = Some(Device {
            class,
            texture_size,
            modes: supported.to_vec(),
        });
    }

    // Only closed enums, limits and switches go to the explicit environment export. No raw wgpu errors or IDs.
    pub fn report(&self, settings: Settings, active: Option<VSync>) -> String {
        let mut lines = vec![
            "[graphics]".to_string(),
            format!("requested: {}", self.preferred.label(Language::English)),
            format!("software only: {}", self.software_only),
            format!("compatibility mode: {}", settings.compatibility),
        ];
        if let (Some(device), Some(api)) = (&self.device, self.current()) {
            lines.push(format!("active API: {}", api.label(Language::English)));
            lines.push(format!("device class: {:?}", device.class));
            lines.push(format!("maximum 2D texture side: {} px", device.texture_size));
            if let Some(sync) = active {
                lines.push(format!("supported presentation modes: {:?}", device.modes));
                lines.push(format!("requested sync: {:?}", settings.vsync.0));
                lines.push(format!("active sync: {sync:?}"));
            }
        }
        if settings.compatibility {
            lines.push("suspended: video, hit effects, contacts".into());
        }
        for (attempt, reason) in &self.failures {
            let api = attempt.api.label(Language::English);
            let class = if attempt.software { "CPU" } else { "default" };
            let status = if *reason == Issue::Interrupted {
                "retry"
            } else {
                "rejected"
            };
            lines.push(format!("{status} {api} ({class}): {reason}"));
        }
        lines.join("\n") + "\n"
    }

    pub fn fallback(&self, language: Language) -> Option<String> {
        let (attempt, issue) = self.failures.first()?;
        let previous = attempt.api.label(language);
        let reason = issue.label(language);
        let current = self.pending.front()?;
        let api = current.api.label(language);
        let device = if current.software { " CPU" } else { "" };
        Some(format!("{previous} · {reason} → {api}{device}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    const WIN: Backends = Backends::VULKAN.union(Backends::DX12).union(Backends::GL);

    #[test]
    fn each_device_can_be_recreated_once_without_looping_or_overriding_software_only() -> Result<()> {
        let mut selection = Selection::with_backends(Backend::Vulkan, true, WIN);
        for api in [Backend::Vulkan, Backend::D3d12, Backend::OpenGl] {
            for _ in 0..2 {
                let selected = selection.open(Ok)?;
                assert!(selected.software);
                assert_eq!(selected.api, api);
                selection.interrupt();
            }
        }
        assert!(selection.open(Ok).is_err());
        Ok(())
    }

    #[test]
    fn command_line_and_preferences_use_the_same_backend_names() -> Result<()> {
        for (name, api) in [
            ("auto", Backend::Auto),
            ("metal", Backend::Metal),
            ("d3d12", Backend::D3d12),
            ("opengl", Backend::OpenGl),
            ("vulkan", Backend::Vulkan),
        ] {
            let options = crate::Options::try_parse_from(["urg-player", "--renderer", name])?;
            assert_eq!(options.renderer, Some(api));
            assert_eq!(serde_json::to_value(api)?, name);
        }
        assert!(crate::Options::try_parse_from(["urg-player", "--renderer", "none"]).is_err());
        Ok(())
    }

    #[test]
    fn failures_fall_through_in_order_without_repeating_the_preference() -> Result<()> {
        let mut selection = Selection::with_backends(Backend::D3d12, false, WIN);
        let mut probes = Vec::new();
        let chosen = selection.open(|attempt| {
            probes.push((attempt.api, attempt.software));
            match attempt.api {
                Backend::D3d12 => return Err(anyhow::anyhow!("sensitive device name")).context(Issue::Device),
                Backend::Vulkan => attempt.check(DeviceType::Cpu)?,
                _ => attempt.check(DeviceType::DiscreteGpu)?,
            }
            Ok(attempt.api)
        })?;
        assert_eq!(chosen, Backend::OpenGl);
        assert_eq!(
            probes,
            [
                (Backend::D3d12, false),
                (Backend::Vulkan, false),
                (Backend::OpenGl, false)
            ]
        );
        assert_eq!(selection.failures[1].1, Issue::Adapter);
        assert_eq!(
            selection.fallback(Language::English).as_deref(),
            Some("D3D12 · device or shader unavailable → OpenGL")
        );
        selection.record(DeviceType::Other, 4096, &[PresentMode::Fifo]);
        let settings = Settings {
            compatibility: true,
            ..Settings::default()
        };
        let report = selection.report(settings, Some(VSync::On));
        assert!(report.contains("active API: OpenGL"));
        assert!(report.contains("device class: Other"));
        assert!(report.contains("supported presentation modes: [Fifo]"));
        assert!(report.contains("suspended: video"));
        assert!(report.contains("rejected D3D12") && report.contains("rejected Vulkan"));
        assert!(!report.contains("sensitive"));
        // A suspended window reuses the working backend.
        assert_eq!(selection.open(|candidate| Ok(candidate.api))?, chosen);
        Ok(())
    }

    #[test]
    fn unavailable_preference_never_opens_a_disabled_backend_or_an_unwanted_gpu() -> Result<()> {
        let mut selection = Selection::with_backends(Backend::Metal, true, WIN);
        let chosen = selection.open(|attempt| {
            assert!(attempt.software);
            assert_ne!(attempt.api, Backend::Metal);
            if attempt.api == Backend::Vulkan {
                attempt.check(DeviceType::IntegratedGpu)?;
            }
            attempt.check(DeviceType::Cpu)?;
            Ok(attempt.api)
        })?;
        assert_eq!(chosen, Backend::D3d12);
        assert_eq!(
            selection.fallback(Language::Chinese).as_deref(),
            Some("Metal · 此构建未包含该后端 → D3D12 CPU")
        );
        Ok(())
    }

    #[test]
    fn all_hardware_candidates_precede_cpu_fallback_and_exhaustion_is_finite() -> Result<()> {
        let mut selection = Selection::with_backends(Backend::Auto, false, WIN);
        let mut tried = Vec::new();
        let actual = selection.open(|attempt| {
            tried.push(attempt.software);
            attempt.check(DeviceType::Cpu)?;
            Ok(attempt.api)
        })?;
        assert_eq!(actual, Backend::Vulkan);
        assert_eq!(tried, [false, false, false, true]);
        let fail = selection.open::<()>(|_| anyhow::bail!(Issue::Configure));
        assert!(fail.is_err());
        assert_eq!(selection.failures.len(), 6);
        assert!(selection.current().is_none());
        assert!(selection.open::<()>(|_| unreachable!()).is_err());
        Ok(())
    }
}
