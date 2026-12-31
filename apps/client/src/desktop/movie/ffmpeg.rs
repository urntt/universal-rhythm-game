//! Optional local FFmpeg backend. No shell, network inputs or chart-supplied paths.

use std::env;
use std::ffi::OsString;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use image::RgbaImage;
use tempfile::TempDir;
use urg_video::grid::Grid;

use super::Issue;

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const HEADER_LIMIT: usize = 256;
const POLL: Duration = Duration::from_millis(16);
const STALL: Duration = Duration::from_secs(5);
const EXE: &str = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };

fn executable(path: &Path) -> bool {
    path.is_absolute()
        && (!cfg!(windows) || path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe")))
        && path.is_file()
}

fn find(override_path: Option<OsString>, search: Option<OsString>) -> Result<PathBuf, Issue> {
    if let Some(path) = override_path {
        let path = PathBuf::from(path);
        return executable(&path).then_some(path).ok_or(Issue::Missing);
    }
    env::split_paths(&search.unwrap_or_default())
        .map(|dir| dir.join(EXE))
        .find(|path| executable(path))
        .ok_or(Issue::Missing)
}

pub(super) fn installed() -> Result<PathBuf, Issue> {
    find(env::var_os("URG_FFMPEG"), env::var_os("PATH"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Container {
    Mov,
    Matroska,
}

impl Container {
    pub(super) fn identify(bytes: &[u8]) -> Result<Self, Issue> {
        if bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
            Ok(Self::Matroska)
        } else if matches!(
            bytes.get(4..8),
            Some(b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip")
        ) {
            Ok(Self::Mov)
        } else {
            Err(Issue::Unsupported)
        }
    }

    /// The extension a system decoder picks its demuxer by.
    pub(super) fn extension(self) -> &'static str {
        match self {
            Self::Mov => "mp4",
            Self::Matroska => "webm",
        }
    }
}

#[derive(PartialEq, Eq)]
enum OutputQueue {
    Probe,
    Single,
    Default,
}

/// Stage just the selected bytes. Random access also works with an MP4
/// whose index follows the media data. The file must outlive any streams opened from it.
pub(super) struct Source {
    dir: TempDir,
    program: PathBuf,
    container: Container,
    preserve_timestamps: bool,
    queue: OutputQueue,
}

#[derive(Clone, Copy)]
pub(super) enum Start {
    At {
        second: u64,
        skip: u64,
        frames: Option<u64>,
    },
    Tail,
}

impl Source {
    pub(super) fn stage(bytes: &[u8], preserve_timestamps: bool, cancelled: impl Fn() -> bool) -> Result<Self, Issue> {
        let container = Container::identify(bytes)?;
        Self::stage_for(installed()?, container, bytes, preserve_timestamps, cancelled)
    }

    /// A source whose FFmpeg is a program that fails, as a broken installation would.
    #[cfg(test)]
    pub(super) fn failing(bytes: &[u8]) -> Result<Self, Issue> {
        let program = env::current_exe().map_err(|_| Issue::Missing)?;
        Self::stage_for(program, Container::identify(bytes)?, bytes, false, || false)
    }

    fn stage_for(
        program: PathBuf,
        container: Container,
        bytes: &[u8],
        preserve_timestamps: bool,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self, Issue> {
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let dir = builder.prefix("urg-video-").tempdir().map_err(|_| Issue::Storage)?;
        let mut file = File::create_new(dir.path().join("clip")).map_err(|_| Issue::Storage)?;
        for chunk in bytes.chunks(256 * 1024) {
            if cancelled() {
                return Err(Issue::Stopped);
            }
            file.write_all(chunk).map_err(|_| Issue::Storage)?;
        }
        Ok(Self {
            dir,
            program,
            container,
            preserve_timestamps,
            queue: OutputQueue::Probe,
        })
    }

    pub(super) fn confirm_queue(&mut self) {
        if self.queue == OutputQueue::Probe {
            self.queue = OutputQueue::Single;
        }
    }

    // FFmpeg 5.1 accepts thread_queue_size only on input. Retry the first
    // failed open once, without a separate version probe or a second process
    // on a working backend. Keep the decision for the rest of this source.
    pub(super) fn retry_default_queue(&mut self) -> bool {
        if self.queue != OutputQueue::Probe {
            return false;
        }
        self.queue = OutputQueue::Default;
        true
    }

    fn command(&self, start: Start, hardware: bool) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.current_dir(self.dir.path())
            .env_remove("FFREPORT")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd.args(["-v", "error", "-nostdin", "-nostats", "-max_alloc", "134217728"])
            .args(["-threads", "2", "-filter_threads", "1", "-max_pixels", "16777216"])
            .args(["-protocol_whitelist", "file"]);
        match self.container {
            Container::Mov => cmd.args(["-f", "mov", "-enable_drefs", "0", "-use_absolute_path", "0"]),
            Container::Matroska => cmd.args(["-f", "matroska"]),
        };
        if hardware {
            cmd.args(["-hwaccel", "auto"]);
        }
        let timing = match start {
            Start::At { second, skip, .. } => {
                // A video-only MP4 or WebM can start at its first picture, whereas an
                // accompanying audio track can put the container start at zero.
                // Seek and sample on the movie clock in both cases.
                let origin = if self.preserve_timestamps {
                    cmd.args(["-copyts", "-seek_timestamp", "1"]);
                    second
                } else {
                    0
                };
                // Include keyframe preroll in the fps filter so the first slot is not filled
                // from a later source frame when the requested second falls between samples.
                cmd.arg("-ss").arg(second.to_string()).arg("-noaccurate_seek");
                // Trim after fps and before scaling. Seeking to a fractional time would
                // change the phase for sources such as 24 fps on a 30 Hz grid.
                let fps = Grid::default().fps();
                let mut grid = format!("fps={fps}:round=up:start_time={origin}:eof_action=pass");
                if skip != 0 {
                    grid.push_str(&format!(",trim=start_frame={skip}"));
                }
                grid
            }
            Start::Tail => {
                // Keep preroll even when the container ends with audio alone. Give every
                // image the same half-second timestamp. fps rounds all of them down to slot
                // zero and EOF up to one, so only the last image survives, even above 30 Hz.
                cmd.args(["-sseof", "-1", "-noaccurate_seek"]);
                String::from("settb=1/2,setpts=1,fps=1:round=down:eof_action=pass")
            }
        };
        let filter = format!(
            "{timing},\
             scale=w='max(1,min(iw*sar,min({WIDTH},{HEIGHT}*dar)))':\
             h='max(1,min(ih,min({HEIGHT},{WIDTH}/dar)))':flags=bilinear,setsar=1"
        );
        cmd.args(["-i", "clip", "-map", "0:V:0", "-an", "-sn", "-dn", "-vf"])
            .arg(filter)
            .args([
                "-threads",
                "1",
                "-c:v",
                "pam",
                "-pix_fmt",
                "rgba",
                "-fps_mode",
                "passthrough",
            ]);
        let frames = match start {
            Start::At { frames, .. } => frames,
            Start::Tail => Some(1),
        };
        if let Some(frames) = frames {
            cmd.arg("-frames:v").arg(frames.to_string());
        }
        if matches!(start, Start::At { .. }) && self.queue != OutputQueue::Default {
            // Each PAM packet is a complete RGBA image. Backpressure should
            // stop the muxer before it queues several frames behind the pipe.
            cmd.args(["-thread_queue_size", "1"]);
        }
        cmd.args(["-f", "image2pipe", "pipe:1"]);
        cmd
    }

    pub(super) fn open(&self, start: Start, hardware: bool) -> Result<Stream, Issue> {
        let mut child = self.command(start, hardware).spawn().map_err(|_| Issue::Missing)?;
        // Keep decoded lookahead on the presentation side, where a wrap can
        // use it. The reader can still prepare the next image during a draw.
        let (send, receive) = mpsc::sync_channel(0);
        let stdout = child.stdout.take();
        let mut stream = Stream {
            child,
            receive: Some(receive),
            reader: None,
        };
        let stdout = stdout.ok_or(Issue::Decode)?;
        let reader = thread::Builder::new()
            .name("video pipe".into())
            .spawn(move || {
                let mut input = BufReader::new(stdout);
                loop {
                    let frame = read_frame(&mut input);
                    let done = !matches!(frame, Ok(Some(_)));
                    if send.send(frame).is_err() || done {
                        break;
                    }
                }
            })
            .map_err(|_| Issue::Decode)?;
        stream.reader = Some(reader);
        Ok(stream)
    }
}

type Decoded = Result<Option<RgbaImage>, Issue>;

/// FFmpeg's PAM encoder includes dimensions per frame. Accept only its bounded RGBA layout,
/// including across resolution changes. Never interpret a partial frame as a clean EOF.
fn read_frame(input: &mut impl BufRead) -> Decoded {
    let mut header = Vec::with_capacity(96);
    loop {
        let buffer = input.fill_buf().map_err(|_| Issue::Decode)?;
        if buffer.is_empty() {
            return if header.is_empty() {
                Ok(None)
            } else {
                Err(Issue::Decode)
            };
        }
        let n = buffer
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(buffer.len(), |index| index + 1);
        if n > HEADER_LIMIT - header.len() {
            return Err(Issue::Decode);
        }
        header.extend_from_slice(&buffer[..n]);
        input.consume(n);
        if header.ends_with(b"\nENDHDR\n") {
            break;
        }
    }
    let mut lines = std::str::from_utf8(&header).map_err(|_| Issue::Decode)?.lines();
    if lines.next() != Some("P7") {
        return Err(Issue::Decode);
    }
    let mut dimension = |key: &str, max| {
        lines
            .next()
            .and_then(|s| s.strip_prefix(key))
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|n| (1..=max).contains(n))
            .ok_or(Issue::Decode)
    };
    let width = dimension("WIDTH ", WIDTH)?;
    let height = dimension("HEIGHT ", HEIGHT)?;
    if !lines.eq(["DEPTH 4", "MAXVAL 255", "TUPLTYPE RGB_ALPHA", "ENDHDR"]) {
        return Err(Issue::Decode);
    }
    let mut rgba = vec![0; (width * height * 4) as usize];
    input.read_exact(&mut rgba).map_err(|_| Issue::Decode)?;
    RgbaImage::from_raw(width, height, rgba).map(Some).ok_or(Issue::Decode)
}

pub(super) struct Stream {
    child: Child,
    receive: Option<Receiver<Decoded>>,
    reader: Option<JoinHandle<()>>,
}

impl Stream {
    pub(super) fn next(&mut self, cancelled: impl Fn() -> bool) -> Decoded {
        let started = Instant::now();
        loop {
            if cancelled() {
                return Err(Issue::Stopped);
            }
            if started.elapsed() >= STALL {
                return Err(Issue::Timeout);
            }
            if let Some(rx) = &self.receive {
                match rx.recv_timeout(POLL) {
                    Ok(Ok(None)) => self.receive = None,
                    Ok(frame) => return frame,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => return Err(Issue::Decode),
                }
            }
            if let Some(status) = self.child.try_wait().map_err(|_| Issue::Decode)? {
                return if status.success() { Ok(None) } else { Err(Issue::Decode) };
            }
            thread::sleep(POLL);
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // Either side may be blocked: release a full queue first, close the pipe by stopping
        // the child, then reap both before deleting the temporary input.
        self.receive.take();
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pam_reads_one_bounded_image_at_a_time() {
        let mut bytes = b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n".to_vec();
        bytes.extend_from_slice(&[0, 1, 2, 3, 4, 5, 6, 7]);
        for length in 1..bytes.len() {
            assert_eq!(read_frame(&mut &bytes[..length]), Err(Issue::Decode));
        }
        let both = bytes.repeat(2);
        let mut input = BufReader::with_capacity(3, &both[..]);
        for _ in 0..2 {
            let image = read_frame(&mut input).expect("read").expect("image");
            assert_eq!(image.dimensions(), (2, 1));
            assert_eq!(image.as_raw(), &[0, 1, 2, 3, 4, 5, 6, 7]);
        }
        assert_eq!(read_frame(&mut input), Ok(None));
        assert_eq!(read_frame(&mut &[0; HEADER_LIMIT + 1][..]), Err(Issue::Decode));
    }

    #[test]
    fn pam_refuses_unexpected_fields_and_excessive_dimensions_before_allocating() {
        let standard = "P7\nWIDTH 2\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n";
        for (key, invalid) in [
            ("P7", "P6"),
            ("WIDTH 2", "WIDTH 0"),
            ("WIDTH 2", "WIDTH 1281"),
            ("HEIGHT 1", "HEIGHT 721"),
            ("HEIGHT 1", "HEIGHT 4294967295"),
            ("DEPTH 4", "DEPTH 3"),
            ("MAXVAL 255", "MAXVAL 0"),
            ("RGB_ALPHA", "RGB"),
            ("ENDHDR", "EOF"),
        ] {
            let mut bytes = standard.replace(key, invalid).into_bytes();
            bytes.extend_from_slice(&[0; 8]);
            assert_eq!(read_frame(&mut &bytes[..]), Err(Issue::Decode));
        }
    }

    #[test]
    #[ignore = "requires FFmpeg"]
    fn staging_keeps_a_single_private_clip_and_releases_it_after_failure() -> std::io::Result<()> {
        let bytes = b"\0\0\0\x14ftypbroken";
        let source = Source::stage(bytes, false, || false).expect("staging");
        let dir = source.dir.path().to_owned();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(dir.metadata()?.permissions().mode() & 0o077, 0);
        }
        assert_eq!(dir.read_dir()?.count(), 1);
        assert_eq!(std::fs::read(dir.join("clip"))?, bytes);
        let mut stream = source
            .open(
                Start::At {
                    second: 0,
                    skip: 0,
                    frames: None,
                },
                false,
            )
            .expect("ffmpeg");
        assert_eq!(stream.next(|| false), Err(Issue::Decode));
        drop(stream);
        drop(source);
        assert!(!dir.exists());
        assert!(matches!(Source::stage(bytes, false, || true), Err(Issue::Stopped)));
        Ok(())
    }

    fn command_source() -> std::io::Result<Source> {
        Ok(Source {
            dir: tempfile::tempdir()?,
            program: env::current_exe()?,
            container: Container::Mov,
            preserve_timestamps: false,
            queue: OutputQueue::Probe,
        })
    }

    #[test]
    fn forward_decode_bounds_the_output_queue_without_changing_input_buffering() -> std::io::Result<()> {
        let source = command_source()?;
        for hardware in [false, true] {
            let command = source.command(
                Start::At {
                    second: 12,
                    skip: 27,
                    frames: Some(18),
                },
                hardware,
            );
            let args: Vec<_> = command.get_args().collect();
            let input = args.iter().position(|&arg| arg == "-i").expect("input");
            assert!(args[..input].iter().all(|&arg| arg != "-thread_queue_size"));
            let queue = args[input..]
                .iter()
                .position(|&arg| arg == "-thread_queue_size")
                .expect("output queue");
            assert_eq!(args[input + queue + 1], "1");
            assert!(
                args[input..]
                    .windows(2)
                    .any(|pair| pair[0] == "-frames:v" && pair[1] == "18")
            );
            assert_eq!(args.last().copied(), Some(std::ffi::OsStr::new("pipe:1")));
            assert!(
                source
                    .command(Start::Tail, hardware)
                    .get_args()
                    .all(|arg| arg != "-thread_queue_size")
            );
        }
        Ok(())
    }

    #[test]
    fn a_queue_retry_is_only_possible_before_the_first_accepted_command() -> std::io::Result<()> {
        let limited = |source: &Source, skip| {
            let command = source.command(
                Start::At {
                    second: 0,
                    skip,
                    frames: None,
                },
                false,
            );
            command.get_args().any(|arg| arg == "-thread_queue_size")
        };
        let mut supported = command_source()?;
        supported.confirm_queue();
        assert!(!supported.retry_default_queue());
        assert!(limited(&supported, 27));

        let mut legacy = command_source()?;
        assert!(legacy.retry_default_queue());
        assert!(!limited(&legacy, 27));
        assert!(!legacy.retry_default_queue());
        legacy.confirm_queue();
        assert!(!legacy.retry_default_queue());
        assert!(!limited(&legacy, 15));
        Ok(())
    }

    #[test]
    fn only_expected_containers_and_absolute_program_paths_are_accepted() {
        assert_eq!(Container::identify(b"\x1a\x45\xdf\xa3"), Ok(Container::Matroska));
        assert_eq!(Container::identify(b"\0\0\0\x14ftyp"), Ok(Container::Mov));
        for bytes in [
            &b""[..],
            b"abc",
            b"#EXTM3U",
            b"file 'test.mp4'",
            b"ftp://site/movie.mp4",
        ] {
            assert_eq!(Container::identify(bytes), Err(Issue::Unsupported));
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(EXE);
        File::create_new(&path).expect("test file");
        let search = env::join_paths([Path::new("."), Path::new(""), dir.path()]).expect("test path");
        assert_eq!(find(None, Some(search.clone())), Ok(path.clone()));
        assert_eq!(find(Some(EXE.into()), Some(search)), Err(Issue::Missing));
        assert_eq!(find(Some(path.clone().into()), None), Ok(path));
        assert_eq!(find(None, None), Err(Issue::Missing));
    }
}
