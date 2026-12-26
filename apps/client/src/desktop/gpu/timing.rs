//! One optional render-pass timestamp pair. Never wait for a readback to submit a frame.

use std::sync::{Arc, OnceLock};

use wgpu::{
    Buffer, BufferDescriptor, BufferUsages, CommandEncoder, Device, QuerySet, Queue, RenderPassTimestampWrites,
};

const COUNT: u32 = 2;
const BYTES: u64 = COUNT as u64 * size_of::<u64>() as u64;

pub(super) fn features(backend: wgpu::Backend, supported: wgpu::Features, live: bool) -> wgpu::Features {
    // The GL backend can resolve directly to client memory, synchronously waiting
    // for the pass even with map_async. Keep that work out of the presentation path.
    if live
        && matches!(
            backend,
            wgpu::Backend::Vulkan | wgpu::Backend::Metal | wgpu::Backend::Dx12
        )
    {
        supported & wgpu::Features::TIMESTAMP_QUERY
    } else {
        wgpu::Features::empty()
    }
}

pub(super) struct Timer {
    queries: QuerySet,
    resolve: Buffer,
    readback: Buffer,
    period_ns: f64,
    pending: Option<Arc<OnceLock<bool>>>,
    pub(super) milliseconds: Option<f64>,
}

impl Timer {
    pub(super) fn new(device: &Device, queue: &Queue) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let period_ns = f64::from(queue.get_timestamp_period());
        if !period_ns.is_finite() || period_ns <= 0.0 {
            return None;
        }
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("URG frame timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: COUNT,
        });
        let buffer = |label, usage| {
            device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size: BYTES,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            queries,
            resolve: buffer(
                "URG timestamp resolve",
                BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC,
            ),
            readback: buffer(
                "URG timestamp readback",
                BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            ),
            period_ns,
            pending: None,
            milliseconds: None,
        })
    }

    pub(super) fn ready(&self) -> bool {
        self.pending.is_none()
    }

    pub(super) fn writes(&self) -> RenderPassTimestampWrites<'_> {
        RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(0),
            end_of_pass_write_index: Some(1),
        }
    }

    pub(super) fn resolve(&self, encoder: &mut CommandEncoder) {
        encoder.resolve_query_set(&self.queries, 0..COUNT, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, BYTES);
    }

    pub(super) fn submitted(&mut self) {
        let ready = Arc::new(OnceLock::new());
        self.pending = Some(ready.clone());
        // A late callback owns only its flag. It cannot modify a new session or retain the renderer.
        self.readback.map_async(wgpu::MapMode::Read, .., move |answer| {
            ready.get_or_init(|| answer.is_ok());
        });
    }

    pub(super) fn collect(&mut self, refresh: bool) {
        // Subsequent queue submissions drive map callbacks. If a sample spans two
        // refreshes, drop the old display value and skip the next request.
        if refresh {
            self.milliseconds = None;
        }
        let Some(&mapped) = self.pending.as_ref().and_then(|flag| flag.get()) else {
            return;
        };
        if !mapped {
            // Do not map a failed buffer again. A new session gets fresh buffers.
            self.milliseconds = None;
            return;
        }
        self.milliseconds = elapsed(&self.readback.slice(..).get_mapped_range(), self.period_ns);
        self.readback.unmap();
        self.pending = None;
    }
}

fn elapsed(bytes: &[u8], period_ns: f64) -> Option<f64> {
    let start = u64::from_ne_bytes(bytes.get(..8)?.try_into().ok()?);
    let end = u64::from_ne_bytes(bytes.get(8..)?.try_into().ok()?);
    // Difference first: absolute tick values can exceed the integer precision of f64.
    let ticks = end.checked_sub(start)?;
    (ticks != 0).then_some(ticks as f64 * period_ns / 1_000_000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_and_synchronous_or_unsupported_backends_skip_the_query() {
        use wgpu::{Backend, Features};

        let timestamp = Features::TIMESTAMP_QUERY;
        for backend in [Backend::Vulkan, Backend::Metal, Backend::Dx12] {
            assert_eq!(features(backend, timestamp | Features::PUSH_CONSTANTS, true), timestamp);
            assert!(features(backend, Features::empty(), true).is_empty());
            assert!(features(backend, timestamp, false).is_empty());
        }
        assert!(features(Backend::Gl, timestamp, true).is_empty());
    }

    #[test]
    fn timing_uses_the_queue_period_and_preserves_small_deltas_near_wrap() {
        let base = u64::MAX - 1_000_000;
        assert_eq!(elapsed(bytemuck::bytes_of(&[base, base + 800_000]), 2.5), Some(2.0));
        assert_eq!(elapsed(bytemuck::bytes_of(&[base, base + 1]), 0.5), Some(0.0000005));
        for pair in [[0, 0], [base, base], [base, 0], [u64::MAX, 1]] {
            assert_eq!(elapsed(bytemuck::bytes_of(&pair), 1.0), None);
        }
        assert_eq!(elapsed(&[1; 8], 1.0), None);
    }
}
