//! GStreamer, loaded at run time so a program still starts where it isn't installed. Only the few C functions
//! below are used; `decodebin` picks whatever demuxer and decoder plugins the system has.

use std::ffi::{CString, c_char, c_int, c_uint, c_void};
use std::path::Path;
use std::ptr;
use std::sync::OnceLock;

use libloading::Library;

use crate::{Error, Picture};

type Gboolean = c_int;
type ClockTime = u64;
const CLOCK_TIME_NONE: ClockTime = u64::MAX;
const STATE_NULL: c_int = 1;
const STATE_PAUSED: c_int = 3;
const STATE_PLAYING: c_int = 4;
const STATE_CHANGE_FAILURE: c_int = 0;
const FORMAT_TIME: c_int = 3;
const SEEK_FLUSH: c_int = 1;
const SEEK_KEY_UNIT: c_int = 1 << 2;
const SEEK_SNAP_BEFORE: c_int = 1 << 5;
const MAP_READ: c_int = 1;
const SECOND: f64 = 1e9;
// How long a state change or a picture may take before the stream counts as stalled.
const WAIT: ClockTime = 5_000_000_000;

// The public layouts of GstMiniObject, GstBuffer and GstMapInfo, which GStreamer 1.x keeps stable.
#[repr(C)]
struct MiniObject {
    kind: usize,
    refcount: c_int,
    lockstate: c_int,
    flags: c_uint,
    copy: *mut c_void,
    dispose: *mut c_void,
    free: *mut c_void,
    priv_uint: c_uint,
    priv_pointer: *mut c_void,
}

#[repr(C)]
struct Buffer {
    mini_object: MiniObject,
    pool: *mut c_void,
    pts: ClockTime,
    dts: ClockTime,
    duration: ClockTime,
    offset: u64,
    offset_end: u64,
}

#[repr(C)]
struct MapInfo {
    memory: *mut c_void,
    flags: c_int,
    data: *mut u8,
    size: usize,
    maxsize: usize,
    user_data: [*mut c_void; 4],
    reserved: [*mut c_void; 4],
}

struct Api {
    // The libraries stay loaded for the functions taken from them.
    _core: Library,
    _app: Library,
    parse_launch: unsafe extern "C" fn(*const c_char, *mut *mut c_void) -> *mut c_void,
    bin_get_by_name: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    set_state: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    get_state: unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int, ClockTime) -> c_int,
    seek_simple: unsafe extern "C" fn(*mut c_void, c_int, c_int, i64) -> Gboolean,
    query_duration: unsafe extern "C" fn(*mut c_void, c_int, *mut i64) -> Gboolean,
    pull_sample: unsafe extern "C" fn(*mut c_void, ClockTime) -> *mut c_void,
    is_eos: unsafe extern "C" fn(*mut c_void) -> Gboolean,
    sample_buffer: unsafe extern "C" fn(*mut c_void) -> *mut Buffer,
    sample_caps: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    sample_segment: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    to_stream_time: unsafe extern "C" fn(*const c_void, c_int, u64) -> u64,
    caps_structure: unsafe extern "C" fn(*mut c_void, c_uint) -> *mut c_void,
    structure_int: unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_int) -> Gboolean,
    buffer_map: unsafe extern "C" fn(*mut Buffer, *mut MapInfo, c_int) -> Gboolean,
    buffer_unmap: unsafe extern "C" fn(*mut Buffer, *mut MapInfo),
    mini_object_unref: unsafe extern "C" fn(*mut c_void),
    object_unref: unsafe extern "C" fn(*mut c_void),
}

// SAFETY: the function pointers come from GStreamer's thread-safe API and the libraries are never unloaded.
unsafe impl Send for Api {}
// SAFETY: as for Send; the struct is never changed after loading.
unsafe impl Sync for Api {}

// Every element the pipeline below names, besides the decoders `decodebin` finds.
const ELEMENTS: [&str; 5] = ["filesrc", "decodebin", "videoconvert", "videoscale", "appsink"];

fn load() -> Option<Api> {
    // SAFETY: these are GStreamer 1.x's own libraries, and each symbol is read with its documented C signature.
    unsafe {
        let core = Library::new("libgstreamer-1.0.so.0").ok()?;
        let app = Library::new("libgstapp-1.0.so.0").ok()?;
        let init: unsafe extern "C" fn(*mut c_int, *mut c_void, *mut *mut c_void) -> Gboolean =
            *core.get(b"gst_init_check\0").ok()?;
        if init(ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) == 0 {
            return None;
        }
        let find: unsafe extern "C" fn(*const c_char) -> *mut c_void = *core.get(b"gst_element_factory_find\0").ok()?;
        let object_unref: unsafe extern "C" fn(*mut c_void) = *core.get(b"gst_object_unref\0").ok()?;
        for name in ELEMENTS {
            let name = CString::new(name).ok()?;
            let factory = find(name.as_ptr());
            if factory.is_null() {
                return None;
            }
            object_unref(factory);
        }
        Some(Api {
            parse_launch: *core.get(b"gst_parse_launch\0").ok()?,
            bin_get_by_name: *core.get(b"gst_bin_get_by_name\0").ok()?,
            set_state: *core.get(b"gst_element_set_state\0").ok()?,
            get_state: *core.get(b"gst_element_get_state\0").ok()?,
            seek_simple: *core.get(b"gst_element_seek_simple\0").ok()?,
            query_duration: *core.get(b"gst_element_query_duration\0").ok()?,
            pull_sample: *app.get(b"gst_app_sink_try_pull_sample\0").ok()?,
            is_eos: *app.get(b"gst_app_sink_is_eos\0").ok()?,
            sample_buffer: *core.get(b"gst_sample_get_buffer\0").ok()?,
            sample_caps: *core.get(b"gst_sample_get_caps\0").ok()?,
            sample_segment: *core.get(b"gst_sample_get_segment\0").ok()?,
            to_stream_time: *core.get(b"gst_segment_to_stream_time\0").ok()?,
            caps_structure: *core.get(b"gst_caps_get_structure\0").ok()?,
            structure_int: *core.get(b"gst_structure_get_int\0").ok()?,
            buffer_map: *core.get(b"gst_buffer_map\0").ok()?,
            buffer_unmap: *core.get(b"gst_buffer_unmap\0").ok()?,
            mini_object_unref: *core.get(b"gst_mini_object_unref\0").ok()?,
            object_unref,
            _core: core,
            _app: app,
        })
    }
}

fn api() -> Result<&'static Api, Error> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(load).as_ref().ok_or(Error::Missing)
}

pub(crate) struct Decoder {
    api: &'static Api,
    pipeline: *mut c_void,
    sink: *mut c_void,
    limit: (u32, u32),
    size: (u32, u32),
    duration: Option<f64>,
    playing: bool,
}

impl Decoder {
    /// Waits for a state change to finish, answering `failed` if it can't.
    fn settle(&self, failed: Error) -> Result<(), Error> {
        // SAFETY: the pipeline is alive until drop.
        let result = unsafe { (self.api.get_state)(self.pipeline, ptr::null_mut(), ptr::null_mut(), WAIT) };
        if result == STATE_CHANGE_FAILURE {
            Err(failed)
        } else {
            Ok(())
        }
    }

    // `decodebin` ranks hardware decoders on its own, so `hardware` changes nothing here.
    pub(crate) fn open(path: &Path, limit: (u32, u32), _hardware: bool) -> Result<Self, Error> {
        let api = api()?;
        let (most_width, most_height) = limit;
        // Keep the path from closing the quoted property.
        let location = path.to_str().filter(|p| !p.contains(['"', '\\'])).ok_or(Error::Path)?;
        // A range for the size lets videoscale keep the shape, as the FFmpeg backend's scale filter does.
        let description = format!(
            "filesrc location=\"{location}\" ! decodebin ! videoconvert ! videoscale ! \
             video/x-raw,format=RGBA,width=[1,{most_width}],height=[1,{most_height}],pixel-aspect-ratio=1/1 ! \
             appsink name=urg sync=false max-buffers=2 enable-last-sample=false"
        );
        let description = CString::new(description).map_err(|_| Error::Path)?;
        let name = c"urg";
        // SAFETY: GStreamer is initialized, and the strings outlive the calls.
        unsafe {
            let pipeline = (api.parse_launch)(description.as_ptr(), ptr::null_mut());
            if pipeline.is_null() {
                return Err(Error::Missing);
            }
            let sink = (api.bin_get_by_name)(pipeline, name.as_ptr());
            let mut reader = Self {
                api,
                pipeline,
                sink,
                limit,
                size: (0, 0),
                duration: None,
                playing: false,
            };
            if sink.is_null() {
                return Err(Error::Decode);
            }
            if (api.set_state)(pipeline, STATE_PAUSED) == STATE_CHANGE_FAILURE {
                return Err(Error::Codec);
            }
            // Prerolling fails when no plugin can demux or decode the clip.
            reader.settle(Error::Codec)?;
            let mut nanoseconds = 0;
            if (api.query_duration)(pipeline, FORMAT_TIME, &mut nanoseconds) != 0 && nanoseconds > 0 {
                reader.duration = Some(nanoseconds as f64 / SECOND);
            }
            Ok(reader)
        }
    }

    // The caps fit the pictures in the limit, so their size is known once the first one is decoded.
    pub(crate) fn size(&self) -> (u32, u32) {
        if self.size == (0, 0) { self.limit } else { self.size }
    }

    pub(crate) fn duration(&self) -> Option<f64> {
        self.duration
    }

    pub(crate) fn seek(&mut self, seconds: f64) -> Result<(), Error> {
        let position = (seconds.max(0.0) * SECOND) as i64;
        // SAFETY: the pipeline is alive until drop.
        let done = unsafe {
            (self.api.seek_simple)(
                self.pipeline,
                FORMAT_TIME,
                SEEK_FLUSH | SEEK_KEY_UNIT | SEEK_SNAP_BEFORE,
                position,
            )
        };
        if done == 0 {
            return Err(Error::Decode);
        }
        // A clip that prerolled can be decoded, so a seek that fails is a failure partway, not a codec.
        self.settle(Error::Decode)
    }

    pub(crate) fn next_picture(&mut self) -> Result<Option<Picture>, Error> {
        let api = self.api;
        // SAFETY: the pipeline, the sink and each pulled sample are alive while used; the mapped data is copied
        // before the buffer is unmapped.
        unsafe {
            if !self.playing {
                if (api.set_state)(self.pipeline, STATE_PLAYING) == STATE_CHANGE_FAILURE {
                    return Err(Error::Decode);
                }
                self.playing = true;
            }
            let sample = (api.pull_sample)(self.sink, WAIT);
            if sample.is_null() {
                return if (api.is_eos)(self.sink) != 0 {
                    Ok(None)
                } else {
                    Err(Error::Decode)
                };
            }
            let result = (|| {
                let buffer = (api.sample_buffer)(sample);
                let caps = (api.sample_caps)(sample);
                if buffer.is_null() || caps.is_null() {
                    return Err(Error::Decode);
                }
                let structure = (api.caps_structure)(caps, 0);
                let (mut width, mut height) = (0, 0);
                let width_key = c"width";
                let height_key = c"height";
                if structure.is_null()
                    || (api.structure_int)(structure, width_key.as_ptr(), &mut width) == 0
                    || (api.structure_int)(structure, height_key.as_ptr(), &mut height) == 0
                {
                    return Err(Error::Decode);
                }
                let width = u32::try_from(width).ok().filter(|&w| w >= 1).ok_or(Error::Decode)?;
                let height = u32::try_from(height).ok().filter(|&h| h >= 1).ok_or(Error::Decode)?;
                // A clip with an edit list, as B-frames bring, keeps its pictures' own timestamps in the buffers
                // and its timeline in the segment.
                let segment = (api.sample_segment)(sample);
                let pts = (*buffer).pts;
                if segment.is_null() || pts == CLOCK_TIME_NONE {
                    return Err(Error::Decode);
                }
                let pts = (api.to_stream_time)(segment, FORMAT_TIME, pts);
                if pts == CLOCK_TIME_NONE {
                    return Err(Error::Decode);
                }
                let mut map: MapInfo = std::mem::zeroed();
                if (api.buffer_map)(buffer, &mut map, MAP_READ) == 0 {
                    return Err(Error::Decode);
                }
                let length = usize::try_from(u64::from(width) * u64::from(height) * 4).map_err(|_| Error::Decode)?;
                let pixels = (map.size >= length && !map.data.is_null())
                    .then(|| std::slice::from_raw_parts(map.data, length).to_vec());
                (api.buffer_unmap)(buffer, &mut map);
                self.size = (width, height);
                Ok(Picture {
                    time: pts as f64 / SECOND,
                    width,
                    height,
                    rgba: pixels.ok_or(Error::Decode)?,
                })
            })();
            (api.mini_object_unref)(sample);
            result.map(Some)
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: both references were taken in open and are released once.
        unsafe {
            (self.api.set_state)(self.pipeline, STATE_NULL);
            if !self.sink.is_null() {
                (self.api.object_unref)(self.sink);
            }
            (self.api.object_unref)(self.pipeline);
        }
    }
}
