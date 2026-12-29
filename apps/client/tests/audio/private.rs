//! Private ALSA and PulseAudio configuration shared by the player and output integration tests.

use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use anyhow::{Context, Result, ensure};

pub const POLL: Duration = Duration::from_millis(5);

pub struct Server(Child);

impl Server {
    pub fn start() -> Result<Self> {
        Self::launch(None)
    }

    // Normally both ALSA names feed one private sink. Only the route test needs independent outputs.
    pub fn launch(separate: Option<&Path>) -> Result<Self> {
        let mut server = Command::new("pulseaudio");
        server.args([
            "-n",
            "--daemonize=no",
            "--use-pid-file=no",
            "--exit-idle-time=30",
            // The null sink's rewind buffer can add two seconds on every ALSA prepare.
            // Disable it only on this private sink so real xruns still exercise recovery.
            "--load=module-null-sink sink_name=urg rate=48000 channels=2 norewinds=true",
        ]);
        if let Some(root) = separate {
            configure_outputs(root, Some("urg_headphones"))?;
            server.arg("--load=module-null-sink sink_name=urg_headphones rate=48000 channels=2 norewinds=true");
        }
        let child = server
            .arg("--load=module-native-protocol-unix")
            .spawn()
            .context("install pulseaudio and libasound2-plugins for the virtual output test")?;
        let mut server = Self(child);
        let deadline = Instant::now() + Duration::from_secs(5);
        let runtime = env::var("PULSE_RUNTIME_PATH")?;
        // Killing the old server can leave a stale socket. Wait until the new one accepts connections.
        while UnixStream::connect(Path::new(&runtime).join("native")).is_err() {
            ensure!(server.0.try_wait()?.is_none(), "private audio server exited");
            ensure!(Instant::now() < deadline, "private audio server did not start");
            thread::sleep(POLL);
        }
        Ok(server)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Only ever stop the test's own process. The socket and state live under the parent's tempdir.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn configure(root: &Path, connected: bool) -> Result<()> {
    configure_outputs(root, connected.then_some("urg"))
}

fn configure_outputs(root: &Path, headphones: Option<&str>) -> Result<()> {
    let primary = r#"pcm.default {
    type pulse
    device urg
    hint { show on description "Test default" }
}
"#;
    let headphones = headphones.map_or_else(String::new, |name| {
        format!(
            r#"pcm.urg_test {{
    type pulse
    device {name}
    hint {{ show on description "Test headphones" }}
}}
"#
        )
    });
    // ALSA can cache the configuration used by the last stream independently
    // of device enumeration. A skipped open allows that old inode to be
    // reused in the same second. Give each private revision a distinct mtime.
    let current = root.join("asound.conf");
    let next = root.join("next.conf");
    fs::write(&next, [primary, &headphones].concat())?;
    if current.try_exists()? {
        let modified = current.metadata()?.modified()? + Duration::from_secs(1);
        fs::File::options().write(true).open(&next)?.set_modified(modified)?;
    }
    fs::rename(next, current)?;
    Ok(())
}

// Set the process-wide configuration before CPAL or any worker starts.
pub fn isolated(name: &str, exercise: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    const CHILD: &str = "URG_PRIVATE_AUDIO_TEST";
    if env::var(CHILD).as_deref() == Ok(name) {
        let runtime = env::var("PULSE_RUNTIME_PATH")?;
        return exercise(Path::new(&runtime));
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    configure(root, true)?;
    // Otherwise even private servers can compete for org.PulseAudio1 on the same X11 display.
    let no_bus = format!("unix:path={}", root.join("no-bus").display());
    let child = Command::new(env::current_exe()?)
        .args(["--ignored", "--exact", name, "--nocapture"])
        .env(CHILD, name)
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root)
        .env("XDG_RUNTIME_DIR", root)
        .env("ALSA_CONFIG_PATH", root.join("asound.conf"))
        .env("PULSE_SERVER", format!("unix:{}", root.join("native").display()))
        .env("DBUS_SESSION_BUS_ADDRESS", &no_bus)
        .env("DBUS_SYSTEM_BUS_ADDRESS", &no_bus)
        .env("PULSE_RUNTIME_PATH", root)
        .env("PULSE_STATE_PATH", root)
        .env("PULSE_COOKIE", root.join("cookie"))
        .output()?;
    let stdout = String::from_utf8_lossy(&child.stdout);
    let stderr = String::from_utf8_lossy(&child.stderr);
    assert!(
        child.status.success() && stdout.contains("1 passed"),
        "{stdout} {stderr}"
    );
    println!("{stdout}");
    Ok(())
}
