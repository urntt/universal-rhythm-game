//! Desktop window, input routing and presentation pacing.

mod finger;
mod logs;
mod text;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use urg_client::diagnostics::{Cause, Event as LogEvent};
use urg_urc::PlayfieldKind;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{CursorIcon, Fullscreen, Window, WindowId};

use self::finger::{Event, Finger};
use crate::backups::{Command as Backup, Task as BackupTask};
use crate::calibrate::Command as Calibrate;
use crate::convert::{Command, Preview};
use crate::diagnostics::{Command as Log, Mode as LogMode, fault};
use crate::gpu::Screen;
use crate::keys;
use crate::library::{Command as Browse, Task as LibraryTask};
use crate::model::{Action, Model, Page, Setting, Update};
use crate::startup::Stage;
use crate::ui::{Hit, Ui};
use crate::worker::Wake;

const DROP_WINDOW: Duration = Duration::from_millis(85);
const WORKER_POLL: Duration = Duration::from_millis(50);
// Give a small selection a moment to complete before requesting a separate loading frame.
const LOADING_FRAME_DELAY: Duration = Duration::from_millis(4);

// The Linux portal and Zenity can return a successful empty multi-selection on cancellation (rfd 0.17).
fn selected_paths(paths: Option<Vec<PathBuf>>) -> Option<Vec<PathBuf>> {
    paths.filter(|files| !files.is_empty())
}

// This clock excludes other threads and time blocked on presentation.
fn thread_time() -> Option<Duration> {
    Some(cpu_time::ThreadTime::try_now().ok()?.as_duration())
}

pub fn run(mut model: Model, size: [u32; 2]) -> Result<()> {
    model.session.reach(Stage::Window);
    let event_loop = EventLoop::new().inspect_err(|_| fault::record(model.profile.root(), Cause::Window, vec![]))?;
    model.wake_on_completion(Wake::Window(event_loop.create_proxy()));
    let mut app = App::new(model, size);
    let result = event_loop.run_app(&mut app);
    if result.is_err() || app.error.is_some() {
        app.model.logs.record(LogEvent::Terminated);
        // Finish any pending startup acknowledgement before writing the next one.
        app.model.logs.finish();
        fault::record(app.model.profile.root(), app.failure, vec![]);
    } else {
        app.model.session.finish();
    }
    app.model
        .profile
        .flush()
        .map_err(|issue| anyhow::anyhow!(issue.message(app.model.settings.language)))?;
    result?;
    app.error.map_or(Ok(()), Err)
}

fn is_field(action: Action) -> bool {
    matches!(
        action,
        Action::Browse(Browse::Search)
            | Action::Log(Log::Edit(_))
            | Action::Convert(Command::EditWidth)
            | Action::EditSpeed(_)
            | Action::Skin(crate::skins::Command::EditName)
    )
}

enum OutputReturn {
    Pointer,
    Keyboard(Preview),
}

struct App {
    screen: Option<Screen>,
    clipboard: Option<arboard::Clipboard>,
    size: [u32; 2],
    model: Model,
    ui: Ui,
    library_focus: Option<(String, String)>,
    output_return: Option<OutputReturn>,
    pending_preview_focus: Option<Preview>,
    error: Option<anyhow::Error>,
    failure: Cause,
    first_window: bool,
    modifiers: ModifiersState,
    drag: Option<Hit>,
    finger: Option<Finger>,
    files: Vec<PathBuf>,
    dropped: Option<Instant>,
    next_frame: Instant,
    loading_frame: Option<Instant>,
    advancing: bool,
    hidden: bool,
    // The pointer is hidden with the controls, a moment into playback (D831).
    cursor_hidden: bool,
}

impl App {
    fn new(model: Model, size: [u32; 2]) -> Self {
        let now = Instant::now();
        Self {
            screen: None,
            clipboard: None,
            size,
            model,
            ui: Ui::default(),
            library_focus: None,
            output_return: None,
            pending_preview_focus: None,
            error: None,
            failure: Cause::Window,
            first_window: true,
            modifiers: ModifiersState::empty(),
            drag: None,
            finger: None,
            files: Vec::new(),
            dropped: None,
            next_frame: now,
            loading_frame: None,
            advancing: false,
            cursor_hidden: false,
            hidden: false,
        }
    }

    fn open_window(&mut self, events: &ActiveEventLoop) -> Result<()> {
        self.cursor_hidden = false;
        let attrs = Window::default_attributes()
            .with_title(if self.model.profile.safe_mode() {
                self.model
                    .t("Universal Rhythm Game · 安全模式", "Universal Rhythm Game · Safe mode")
            } else {
                "Universal Rhythm Game"
            })
            .with_inner_size(LogicalSize::new(self.size[0], self.size[1]))
            .with_min_inner_size(LogicalSize::new(320, 280));
        self.attach(Arc::new(events.create_window(attrs)?))
    }

    fn attach(&mut self, window: Arc<Window>) -> Result<()> {
        self.model.session.reach(Stage::Renderer);
        let screen = Screen::new(window, &mut self.model.graphics, self.model.settings.vsync.0)
            .inspect_err(|_| self.failure = Cause::Graphics)?;
        self.model.session.reach(Stage::FirstFrame);
        self.model.backend = screen.name().to_owned();
        fault::renderer(&self.model.backend);
        if self.first_window {
            self.first_window = false;
            if self.model.start_recording().is_err() {
                self.model
                    .tell(self.model.t("日志不可用，继续运行", "Log unavailable. Continuing."));
            }
        }
        self.model.logs.record(LogEvent::RendererReady);
        if let Some(message) = self.model.graphics.fallback(self.model.settings.language) {
            self.model.logs.record(LogEvent::Fallback);
            if self.model.notice.is_none() {
                self.model.tell(message);
            }
        }
        self.screen = Some(screen);
        self.refresh_sync();
        self.redraw();
        Ok(())
    }

    fn refresh_sync(&mut self) {
        if let Some(screen) = &mut self.screen {
            let wanted = self.model.settings.vsync.0;
            let active = screen.vsync(wanted);
            self.model.active_sync = Some(active);
            if active != wanted {
                self.model.logs.record(LogEvent::SyncFallback);
            }
        }
    }

    fn redraw(&mut self) {
        // Any other input or completed task already requests an up-to-date frame.
        self.loading_frame = None;
        if let Some(screen) = &self.screen {
            screen.window.request_redraw();
        }
    }

    fn poll_loading(&mut self, now: Instant) -> Option<Instant> {
        let deadline = self.loading_frame?;
        if now < deadline {
            return Some(deadline);
        }
        self.redraw();
        None
    }

    fn wants_animation_frame(&self) -> bool {
        // A zero-sized surface may not generate an Occluded event. Wait for Resized
        // instead of repeatedly scheduling the last frame of a paused preview.
        !self.hidden
            && !self.ui.scene.size.contains(&0.0)
            && (self.advancing || self.model.animating() || self.ui.feedback.animating())
    }

    fn paint(&mut self) -> Result<bool> {
        self.loading_frame = None;
        // Temporary sessions cannot defer a renderer change to the next launch.
        let selected = self.model.settings.renderer;
        if self.model.profile.live_renderer()
            && self.model.graphics.preferred() != selected
            && let Some(window) = self.screen.as_ref().map(|screen| screen.window.clone())
        {
            self.interrupted();
            self.screen = None;
            self.model.graphics = crate::gpu::Selection::new(selected, self.model.graphics.software_only);
            self.attach(window)?;
            let text = self
                .model
                .graphics
                .fallback(self.model.settings.language)
                .unwrap_or_else(|| self.model.backend.clone());
            self.model.tell(text);
        }
        let Some(screen) = self.screen.as_mut() else {
            return Ok(false);
        };
        let physical = screen.window.inner_size();
        if physical.width == 0 || physical.height == 0 || self.hidden {
            self.model.clear_monitor();
            screen.clear_timer();
            if physical.width == 0 || physical.height == 0 {
                self.ui.scene.begin([0.0; 2], self.ui.scene.clear);
            }
            self.discard_frame();
            return Ok(false);
        }
        let size = physical.to_logical::<f32>(screen.window.scale_factor());
        let now = Instant::now();
        self.advancing = self.model.animating();
        let measuring = self.advancing && self.model.settings.monitor && self.model.page == Page::Player;
        let cpu_start = if measuring { thread_time() } else { None };
        if !measuring {
            self.model.clear_monitor();
        }
        let fps = self.model.settings.fps;
        self.next_frame = if fps == 0 {
            now
        } else {
            now + Duration::from_secs_f64(1.0 / f64::from(fps))
        };
        // A held button, a dragged slider or a finger on the screen keeps the controls shown (D831).
        if self.drag.is_some() || self.finger.is_some() {
            self.model.reveal_controls();
        }
        self.ui.seeking = self.drag.is_some_and(|hit| hit.action == Action::Seek)
            || self.finger.as_ref().is_some_and(Finger::seeking);
        self.ui.feedback.held = self.finger.is_some() || self.drag.is_some() || self.ui.hud_drag.is_some();
        self.ui.render(&mut self.model, [size.width, size.height])?;
        if self.ui.quiet != self.cursor_hidden {
            self.cursor_hidden = self.ui.quiet;
            screen.window.set_cursor_visible(!self.cursor_hidden);
        }
        // A new session has no report yet. Retire pending reads even if pause
        // and resume were both handled between redraws.
        match screen.draw(&self.ui.scene, self.model.monitor.is_some()) {
            Ok(false) => {
                // A recoverable surface error can drop this frame after layout has already run.
                self.discard_frame();
                Ok(false)
            }
            Ok(true) => {
                if let Some((word, byte)) = self.ui.ime_target() {
                    screen.ime_position(&self.ui.scene, word, byte);
                }
                if measuring {
                    let finished = Instant::now();
                    let cpu = cpu_start.and_then(|start| thread_time()?.checked_sub(start));
                    self.model.gpu_ms = screen.gpu_ms();
                    if self.model.sample_draw {
                        self.model.stage_draw = Some(screen.stage_draw());
                        self.model.observe_audio(self.ui.scene.stage_time, finished);
                        self.model.sample_memory(screen.graphics_memory());
                    }
                    self.model.submitted(now, finished, cpu);
                }
                if self.model.session.ready() {
                    self.startup_notice();
                }
                Ok(true)
            }
            Err(problem) => {
                // Release the old surface before binding the replacement to the same native window.
                let window = screen.window.clone();
                self.interrupted();
                self.screen = None;
                self.model
                    .logs
                    .record(match problem.downcast_ref::<crate::gpu::Fault>() {
                        Some(crate::gpu::Fault::Lost) => LogEvent::DeviceLost,
                        _ => LogEvent::PresentationFailed,
                    });
                self.model.graphics.interrupt();
                self.attach(window).map_err(|error| error.context(problem))?;
                if self.model.logs.mode == LogMode::Runtime {
                    self.model.log_action(Log::Show(LogMode::Runtime), false);
                }
                self.advancing = false;
                let message = self.model.t("图形设备已重建", "Graphics device restored");
                self.model.tell(format!("{message} · {}", self.model.backend));
                Ok(false)
            }
        }
    }

    fn startup_notice(&mut self) {
        let message = if self.model.session.unavailable {
            self.model.logs.record(LogEvent::LaunchUnavailable);
            self.model.t(
                "无法保存启动记录，请检查数据目录",
                "Could not track startup. Check the data folder.",
            )
        } else if self.model.session.interrupted {
            self.model.logs.record(LogEvent::UncleanExit);
            self.model.t(
                "上次异常退出，可在日志中检查",
                "Last run ended unexpectedly. Check Logs.",
            )
        } else {
            return;
        };
        if self.model.notice.is_none() {
            self.model.tell(message);
            self.redraw();
        }
    }

    fn dropped_file(&mut self, path: PathBuf, now: Instant) {
        // winit sends one event per path, including each asset in a single drop.
        self.model.library.cancel_open();
        self.model.studio.queued_input = None;
        self.dropped = Some(now + DROP_WINDOW);
        self.files.push(path);
    }

    fn cancel_files(&mut self) {
        self.pending_preview_focus = None;
        self.model.studio.queued_input = None;
        self.dropped = None;
        self.files.clear();
    }

    fn poll_drop(&mut self, now: Instant) {
        if self.dropped.is_some_and(|deadline| deadline <= now) {
            let files = std::mem::take(&mut self.files);
            let page = self.model.page;
            self.selected(&files);
            if self.model.page != page {
                self.changed_page(page);
            }
        }
    }

    fn selected(&mut self, files: &[PathBuf]) {
        self.blur_input();
        if self.model.page == Page::Convert && self.model.studio.task().is_some() {
            // Delay reading the files until the current job releases the workspace.
            self.model.library.cancel_open();
            self.cancel_files();
            self.model.studio.queued_input = Some(files.to_vec());
            self.ui.focus = None;
            self.redraw();
            return;
        }
        let result = self.model.open_paths(files);
        self.file_result(result);
    }

    fn file_result(&mut self, result: Result<()>) {
        self.cancel_files();
        if let Err(error) = result {
            self.model.library_problem(LibraryTask::Files, &error);
        } else if !self.model.library.opening() {
            self.ui.focus = None;
            self.output_return = None;
        }
        self.redraw();
    }

    fn fullscreen(&self) {
        if let Some(screen) = &self.screen {
            let window = &screen.window;
            let mode = window.fullscreen().is_none().then_some(Fullscreen::Borderless(None));
            window.set_fullscreen(mode);
        }
    }

    fn backup_dialog(&mut self, command: Backup) {
        let picker = rfd::FileDialog::new().add_filter("URG backup", &["zip"]);
        let (task, paths) = if command == Backup::Inspect {
            let title = self
                .model
                .t("选择完整备份及后续增量", "Select the full backup and its increments");
            let Some(paths) = selected_paths(picker.set_title(title).pick_files()) else {
                return;
            };
            (BackupTask::Inspect, paths)
        } else {
            let incremental = command == Backup::Increment;
            let task = if incremental {
                BackupTask::Increment
            } else {
                BackupTask::Export
            };
            let title = self.model.t("备份另存为新文件", "Save backup as a new file");
            let name = if incremental {
                "urg-increment.zip"
            } else {
                "urg-backup.zip"
            };
            let Some(path) = picker.set_title(title).set_file_name(name).save_file() else {
                return;
            };
            (task, vec![path])
        };
        if let Err(error) = self.model.start_backup(task, paths) {
            self.model.tell(error.to_string());
        }
    }

    fn dispatch(&mut self, action: Action, reverse: bool, fraction: Option<f64>) {
        self.ui.feedback.cancel_pause();
        if self.model.backups.task() == Some(BackupTask::Restore) {
            return;
        }
        if let Action::Backup(command) = action
            && !self.model.can_backup(command)
        {
            return;
        }
        // A queued click may refer to the previous log page or filter. Reject it before
        // blurring an active draft, accessing the clipboard or opening a native file dialog.
        if let Action::Log(Log::Copy(target) | Log::Export(target)) = action
            && (self.model.page != Page::Diagnostics || !self.model.logs.can_export(target))
        {
            return;
        }
        // A remembered keyboard selection is inactive while the form is
        // disabled. In particular, never open a second native file picker.
        if matches!(action, Action::Convert(_)) && self.model.studio.task().is_some() {
            return;
        }
        let page = self.model.page;
        let mode = self.model.logs.mode;
        // Sliding a note speed keeps its typed value open (D813). A music speed picked from its list replaces the
        // one being typed (D814).
        let picking_rate =
            matches!(action, Action::Pick(_)) && self.model.menu.is_some_and(|menu| menu.owner == Action::Speed);
        if !picking_rate
            && !matches!(
                action,
                Action::Browse(Browse::Confirm) | Action::SlideSpeed(_) | Action::EditSpeed(_)
            )
        {
            self.blur_input();
        }
        let clearing = self.model.library.browser.confirming;
        match action {
            Action::Browse(Browse::Pick(card, level)) if self.model.library.needs_files(card) => {
                let title = self
                    .model
                    .t("选择原谱面及相同的媒体", "Select the original chart and its media");
                let picker = rfd::FileDialog::new().set_title(title);
                if let Some(files) = selected_paths(picker.pick_files()) {
                    self.cancel_files();
                    if let Err(error) = self.model.reselect(card, level, &files) {
                        self.model.library_problem(LibraryTask::Reselect, &error);
                    }
                }
            }
            Action::Backup(command @ (Backup::Inspect | Backup::Export | Backup::Increment)) => {
                self.backup_dialog(command);
            }
            Action::Skin(command @ (crate::skins::Command::Install | crate::skins::Command::InstallFolder)) => {
                if self.model.popup == Some(crate::model::Popup::Skins)
                    && !self.model.skins.busy()
                    && !self.model.skins.disabled()
                {
                    let picker = rfd::FileDialog::new();
                    if command == crate::skins::Command::InstallFolder {
                        let title = self.model.t("选择一个皮肤文件夹", "Choose a skin folder");
                        if let Some(path) = picker.set_title(title).pick_folder() {
                            self.model.skins.install_folder(path);
                        }
                    } else {
                        let title = self.model.t("安装本地皮肤包", "Install local skin");
                        let types = ["urs", "zip", "adx", "prpr"];
                        if let Some(path) = picker.set_title(title).add_filter(title, &types).pick_file() {
                            self.model.skins.install(path);
                        }
                    }
                }
            }
            Action::Open | Action::OpenPreview => {
                self.model.pause();
                // With Shift or the other mouse button it picks a folder, such as an unpacked Phira package (D820).
                let files = if reverse {
                    let title = self.model.t("选择谱面所在的文件夹", "Choose the chart's folder");
                    rfd::FileDialog::new()
                        .set_title(title)
                        .pick_folder()
                        .map(|folder| vec![folder])
                } else {
                    let title = self.model.t("选择一份谱面及其媒体", "Choose a chart and its media");
                    selected_paths(rfd::FileDialog::new().set_title(title).pick_files())
                };
                if let Some(files) = files {
                    if action == Action::OpenPreview {
                        let result = self.model.preview_paths(&files);
                        self.file_result(result);
                    } else {
                        self.selected(&files);
                    }
                }
            }
            Action::Fullscreen => self.fullscreen(),
            Action::Log(Log::Copy(target)) => self.copy_report(self.model.logs.export(target)),
            Action::Log(Log::Export(target)) => self.export_report(target.name(), |model| model.logs.export(target)),
            Action::CopySync if self.model.sync_report.is_some() => self.copy_report(self.model.sync_export()),
            Action::ExportSync if self.model.sync_report.is_some() => {
                self.export_report("urg-playback-sync.json", Model::sync_export);
            }
            Action::Convert(Command::Save(kind)) => {
                if let Some(product) = &self.model.studio.product {
                    let title = self.model.t("请另存为新文件", "Save as a new file");
                    let picker = rfd::FileDialog::new()
                        .set_title(title)
                        .set_file_name(kind.name(product));
                    if let Some(path) = picker.save_file()
                        && let Err(error) = self.model.studio.save(kind, path)
                    {
                        self.model.tell(error.to_string());
                    }
                }
            }
            Action::Convert(Command::Unpack(side)) => {
                let title = self.model.t("选择空目录解包", "Extract to an empty folder");
                if let Some(path) = rfd::FileDialog::new().set_title(title).pick_folder()
                    && let Err(error) = self.model.studio.unpack(side, path)
                {
                    self.model.tell(error.to_string());
                }
            }
            _ => {
                if matches!(
                    action,
                    Action::Browse(Browse::Pick(..))
                        | Action::Convert(Command::Current | Command::Demo(_) | Command::Preview(_))
                ) {
                    self.cancel_files();
                }
                if let Err(error) = self.model.apply(action, reverse, fraction) {
                    let title = self.model.t("操作未完成", "Could not finish");
                    let message = format!("{title} · {error}");
                    if matches!(
                        action,
                        Action::Calibrate(Calibrate::Listen | Calibrate::Current | Calibrate::Suggested)
                            | Action::TestOutput(_)
                    ) {
                        self.model.tell_output(message);
                    } else if error.is::<crate::convert::InvalidWidth>() {
                        self.model.tell_width_error(message);
                    } else {
                        self.model.tell(message);
                    }
                } else if action == Action::Difficulty && self.model.library.pending_difficulty().is_some() {
                    self.cancel_files();
                } else if let Action::Convert(Command::Preview(kind)) = action {
                    self.pending_preview_focus = (self.ui.focus == Some(action)).then_some(kind);
                }
                if action == Action::Adjust(Setting::Vsync) {
                    self.refresh_sync();
                }
            }
        }
        if clearing != self.model.library.browser.confirming {
            self.history_prompt_changed();
        }
        // Restore and Confirm share neither a pointer target nor a keyboard activation. A
        // second Enter cancels unless the user explicitly moves to Confirm.
        if action == Action::Backup(Backup::Arm) && self.model.backups.confirming {
            self.ui.focus = Some(Action::Backup(Backup::Cancel));
        } else if action == Action::Backup(Backup::Cancel) {
            self.ui.focus = Some(Action::Backup(Backup::Arm));
        } else if action == Action::Backup(Backup::Close) {
            self.ui.focus = Some(Action::Backup(Backup::Inspect));
        }
        if let Some(input) = self.input_action() {
            self.ui.focus = Some(input);
            if let Some(screen) = &self.screen {
                screen.window.set_ime_allowed(true);
            }
        }
        if page != self.model.page {
            self.changed_page(page);
        } else if matches!(action, Action::Browse(Browse::Filter | Browse::Order | Browse::Reset))
            || self.ui.library_results_changed(&self.model)
        {
            // Changing the toolbar still invalidates its buttons when both result sets are empty.
            self.retire_results();
        } else if mode != self.model.logs.mode
            || (page == Page::Diagnostics && self.model.logs.busy())
            || matches!(action, Action::Backup(_))
        {
            if mode != self.model.logs.mode && self.model.logs.fields.active.is_none() {
                self.ui.focus = self
                    .model
                    .logs
                    .confirming()
                    .then(|| crate::ui::diagnostics::back(&self.model.logs));
            }
            self.ui.retire_controls();
            self.cancel_input();
        }
        let pending = match action {
            Action::Difficulty => self.model.library.pending_difficulty().is_some(),
            Action::Browse(Browse::Pick(..)) => self.model.library.opening(),
            Action::Switch(_) => self.model.requested_layout().is_some(),
            _ => false,
        };
        if pending && !self.model.animating() {
            self.loading_frame
                .get_or_insert_with(|| Instant::now() + LOADING_FRAME_DELAY);
        } else {
            self.redraw();
        }
    }

    fn retire_results(&mut self) {
        // A card index belongs to the old query. Preserve search input and the stable toolbar
        // controls so further text, sort and filter keys work before the next redraw.
        if matches!(self.ui.focus, Some(Action::Browse(Browse::Pick(..) | Browse::Reset))) {
            self.ui.focus = None;
        }
        self.ui.retire_controls();
        if self.finger.is_some() || self.drag.is_some() {
            self.cancel_input();
        }
    }

    fn changed_page(&mut self, previous: Page) {
        // A background preview can finish while the user is editing the conversion form.
        self.blur_input();
        self.cancel_files();
        self.ui.retire_controls();
        let focus = self.ui.focus.take();
        // Returning to the converter consumes the preview's back destination.
        // Leaving it normally must not send the user around the same loop.
        if self.model.page == Page::Convert {
            if let Some(OutputReturn::Keyboard(kind)) = self.output_return.take() {
                self.ui.focus = Some(Action::Convert(Command::Preview(kind)));
            }
        } else if self.model.page == Page::Library {
            self.output_return = None;
        }
        if previous == Page::Library
            && self.model.page == Page::Player
            && matches!(focus, Some(Action::Browse(Browse::Pick(..) | Browse::Search)))
        {
            // Both direct picks and background reopens have now installed the
            // song. A later difficulty change must not move the return point.
            self.library_focus = self
                .model
                .library
                .active()
                .map(|entry| (entry.card.id.clone(), entry.selected.clone()));
        } else if self.model.page == Page::Library
            && let Some((package, level)) = self.library_focus.take()
        {
            self.ui.focus = Some(Action::Browse(self.model.library.focus_target(&package, &level)));
        }
        self.cancel_input();
    }

    fn continue_selection(&mut self, writing: bool) {
        if self.model.studio.task().is_some() || self.model.page != Page::Convert {
            return;
        }
        if writing && (self.dropped.is_some() || self.model.studio.queued_input.is_some()) {
            // A write can finish while the last drop is still collecting attachments.
            // Keep the output and the error together so the user can retry a failed write.
            if self.model.studio.error.is_some() {
                self.cancel_files();
                self.model.tell(self.model.t(
                    "写入未完成，已保留原输入。请检查错误后重试。",
                    "Could not finish writing. Kept the previous input so you can retry.",
                ));
                return;
            }
            if let Some(message) = self.model.saved_message() {
                self.model.tell(message);
            }
        }
        if let Some(files) = self.model.studio.queued_input.take() {
            let focus = self.ui.focus;
            let result = self.model.open_paths(&files);
            self.file_result(result);
            self.ui.focus = focus;
        }
    }

    fn poll_model(&mut self) {
        let page = self.model.page;
        let writing = self.model.studio.writing();
        let vsync = self.model.settings.vsync;
        let update = self.model.poll();
        if update != Update::Idle {
            if update == Update::FileOpened {
                self.ui.focus = None;
                self.output_return = None;
                self.cancel_input();
            } else if update == Update::DifficultyOpened {
                // A held pointer belongs to the previous timeline, but keyboard navigation
                // and the route back to a converted output still belong to this package.
                self.cancel_input();
            } else if update == Update::OutputOpened {
                self.output_return = Some(
                    self.pending_preview_focus
                        .take()
                        .map_or(OutputReturn::Pointer, OutputReturn::Keyboard),
                );
            }
            if self.model.library.opening_task() != Some(LibraryTask::Output) {
                self.pending_preview_focus = None;
            }
            if vsync != self.model.settings.vsync {
                self.refresh_sync();
            }
            if page != self.model.page {
                self.changed_page(page);
            } else if self.ui.library_results_changed(&self.model) {
                self.retire_results();
            } else {
                self.continue_selection(writing);
            }
            self.redraw();
        }
    }

    fn scroll(&mut self, delta: f32) {
        self.ui.feedback.cancel_pause();
        self.input_seen();
        // Until layout is visible, a zero scroll limit means unknown, not the top of the page.
        if self.ui.hits.is_empty() {
            return;
        }
        if self.model.menu.is_some() {
            if delta != 0.0 {
                self.model.move_menu(if delta > 0.0 { 1 } else { -1 });
                self.redraw();
            }
            return;
        }
        if self.model.scroll_by(delta, self.ui.scroll_limit) {
            self.ui.focus = None;
            self.redraw();
        } else if self.model.page == Page::Player && delta != 0.0 {
            self.dispatch(Action::Step(if delta < 0.0 { 1 } else { -1 }), false, None);
        }
    }

    fn stop_text_drag(&mut self) {
        if self.drag.is_some_and(|hit| is_field(hit.action)) {
            self.drag = None;
        }
    }

    fn history_prompt_changed(&mut self) {
        self.ui.retire_controls();
        if matches!(
            self.ui.focus,
            Some(Action::Browse(Browse::Clear | Browse::Cancel | Browse::Confirm))
        ) {
            self.ui.focus = Some(Action::Browse(if self.model.library.browser.confirming {
                Browse::Cancel
            } else {
                Browse::Clear
            }));
        }
    }

    fn blur_input(&mut self) {
        self.stop_text_drag();
        if self.input_action().is_some()
            && let Some(screen) = &self.screen
        {
            screen.window.set_ime_allowed(false);
        }
        let clearing = self.model.library.browser.confirming;
        self.model.library.browser.blur();
        if clearing {
            self.history_prompt_changed();
        }
        self.model.logs.fields.blur();
        self.model.studio.width_editor = None;
        self.model.skins.editor = None;
        self.model.clear_width_error();
        // Leaving a note speed keeps what was typed, within its limits (D813).
        if let Err(error) = self.model.commit_speed() {
            self.model.tell(format!("{error:#}"));
        }
    }

    /// Any input shows the hidden controls again, as on the web player (D831).
    fn input_seen(&mut self) {
        self.model.reveal_controls();
        if self.ui.quiet {
            self.redraw();
        }
    }

    fn key(&mut self, code: KeyCode, repeat: bool) {
        self.ui.feedback.cancel_pause();
        self.input_seen();
        self.ui.feedback.keyboard = true;
        if self.finger.is_some() || self.ui.chart_drag.is_some() {
            self.cancel_input();
        }
        let page = self.model.page;
        if let Some(menu) = self.model.menu {
            // An open list takes the keys that move through it. Any other key closes it first.
            match code {
                KeyCode::ArrowDown => self.model.move_menu(1),
                KeyCode::ArrowUp => self.model.move_menu(-1),
                KeyCode::Home => self.model.move_menu(isize::MIN),
                KeyCode::End => self.model.move_menu(isize::MAX),
                KeyCode::PageDown => self.model.move_menu(5),
                KeyCode::PageUp => self.model.move_menu(-5),
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space if !repeat => {
                    self.dispatch(Action::Pick(menu.selected), false, None);
                    self.ui.focus = Some(menu.owner);
                }
                _ => {
                    self.model.menu = None;
                    self.ui.focus = Some(menu.owner);
                    self.redraw();
                    if matches!(code, KeyCode::Escape | KeyCode::Tab) {
                        return;
                    }
                }
            }
            if self.model.menu.is_some() || matches!(code, KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space) {
                self.redraw();
                return;
            }
        }
        match code {
            KeyCode::Space if self.model.calibration.active() => {
                if !repeat && self.modifiers.is_empty() {
                    self.dispatch(Action::Calibrate(Calibrate::Tap), false, None);
                }
            }
            KeyCode::Escape if repeat => {}
            KeyCode::Escape if self.model.testing_output() => {
                self.dispatch(Action::StopOutputTest, false, None);
            }
            KeyCode::Escape if self.model.calibration.active() || self.model.calibration.checking() => {
                self.dispatch(Action::Calibrate(Calibrate::Stop), false, None);
            }
            KeyCode::Escape if self.model.library.opening() || self.dropped.is_some() => {
                self.model.library.cancel_open();
                self.cancel_files();
                self.redraw();
            }
            KeyCode::Tab => {
                if let Err(error) = self.ui.tab_on_page(&mut self.model, self.modifiers.shift_key()) {
                    let title = self.model.t("操作未完成", "Could not finish");
                    self.model.tell(format!("{title} · {error}"));
                }
                self.redraw();
            }
            KeyCode::Escape if self.model.shortcuts => {
                self.dispatch(Action::Shortcuts, false, None);
            }
            KeyCode::Escape if self.model.menu.is_none() && self.model.popup.is_some() => {
                if let Some(popup) = self.model.popup {
                    self.dispatch(Action::Popup(popup), false, None);
                }
            }
            KeyCode::Escape if self.model.editing_layout => {
                self.ui.hud_drag = None;
                self.dispatch(Action::EditLayout, false, None);
            }
            KeyCode::Escape if page == Page::Diagnostics => self.log_back(),
            KeyCode::Escape => {
                if self.model.backups.confirming {
                    self.dispatch(Action::Backup(Backup::Cancel), false, None);
                } else if self.model.library.browser.confirming {
                    self.blur_input();
                    self.redraw();
                } else if self.screen.as_ref().is_some_and(|s| s.window.fullscreen().is_some()) {
                    self.fullscreen();
                } else if self.ui.focus.take().is_some() {
                    self.redraw();
                } else if page != Page::Library {
                    let back = match page {
                        Page::Player if self.output_return.is_some() => Page::Convert,
                        Page::Player => Page::Library,
                        Page::Device(_) => Page::Outputs,
                        Page::Sync => Page::Calibration,
                        Page::Backups | Page::Calibration | Page::Outputs => Page::Settings,
                        _ => Page::Player,
                    };
                    self.dispatch(Action::Page(back), false, None);
                }
            }
            KeyCode::ArrowDown | KeyCode::PageDown if self.ui.scroll_limit > 0.0 => self.scroll(96.0),
            KeyCode::ArrowUp | KeyCode::PageUp if self.ui.scroll_limit > 0.0 => self.scroll(-96.0),
            KeyCode::Home if self.ui.scroll_limit > 0.0 => self.scroll(-self.ui.scroll_limit),
            KeyCode::End if self.ui.scroll_limit > 0.0 => self.scroll(self.ui.scroll_limit),
            _ => {
                let ring = match self.model.requested_layout() {
                    Some(field) => field.kind() == PlayfieldKind::Ring,
                    None => self
                        .model
                        .song
                        .as_ref()
                        .is_some_and(|s| s.player.view().field() == PlayfieldKind::Ring),
                };
                let binding = keys::shortcut(code, self.modifiers, page, self.ui.focus, ring, repeat);
                let activates = matches!(code, KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space);
                if let Some((action, reverse)) = binding {
                    // Enter or Space on a button with a list opens it. Letter shortcuts and the arrow keys
                    // still step to the next choice (D794).
                    if activates && self.ui.focus == Some(action) && self.model.open_menu(action) {
                        self.redraw();
                    } else {
                        self.dispatch(action, reverse, None);
                    }
                }
            }
        }
        // Keyboard users resume at the control that opens the child page. Let
        // layout reveal its current row after resizing or reordering devices.
        // Resetting an offline device removes that row altogether.
        let target = match (page, self.model.page) {
            (Page::Device(key), Page::Outputs) if self.model.check_device(key).is_ok() => Action::Page(page),
            (Page::Device(_), Page::Outputs) => Action::Page(Page::Settings),
            (Page::Device(_) | Page::Outputs, Page::Settings) => Action::Adjust(Setting::OutputDevice),
            (Page::Sync, Page::Calibration) => Action::Page(page),
            (Page::Calibration | Page::Backups | Page::Diagnostics, Page::Settings) => Action::Page(page),
            _ => return,
        };
        self.ui.focus = Some(target);
    }

    fn pointer_action(&mut self, action: Action, reverse: bool, fraction: Option<f64>) {
        if action == Action::Toggle && self.model.settings.double_pause && self.model.is_playing() {
            if !self.ui.feedback.confirm_pause(self.model.clock()) {
                self.ui.focus = None;
                self.redraw();
                return;
            }
        } else {
            self.ui.feedback.cancel_pause();
        }
        if action == Action::DismissNotice {
            self.model.notice = None;
            self.redraw();
            return;
        }
        self.ui.focus = None;
        if !reverse && self.model.menu.is_none() && self.model.open_menu(action) {
            self.redraw();
            return;
        }
        // Avoid one synchronous library transaction per pointer event. Cancelling drops the preview.
        if let Action::Adjust(key @ (Setting::ChartOffset | Setting::ChartMusic)) = action
            && let Some(fraction) = fraction
        {
            self.ui.chart_drag = Some((key, fraction));
            self.redraw();
        } else {
            self.dispatch(action, reverse, fraction);
        }
    }

    fn end_drag(&mut self) {
        self.drag = None;
        if self.ui.seeking || self.ui.feedback.held {
            self.redraw();
        }
        // A part of the HUD stays where it was let go (D819).
        if let Some(drag) = self.ui.hud_drag.take() {
            if let Some((area, panel)) = drag.placed {
                self.model.place_part(drag.part, drag.side, area, panel);
            }
            self.redraw();
        }
        if let Some((key, fraction)) = self.ui.chart_drag.take() {
            self.dispatch(Action::Adjust(key), false, Some(fraction));
        }
    }

    fn pointer(&mut self, position: PhysicalPosition<f64>) {
        self.input_seen();
        let Some(screen) = &self.screen else { return };
        let point = position.to_logical::<f32>(screen.window.scale_factor());
        let coords = [point.x, point.y];
        let hit = self.ui.hit(coords);
        let cursor = if hit.is_some_and(|h| is_field(h.action)) {
            CursorIcon::Text
        } else if hit.is_some() {
            CursorIcon::Pointer
        } else {
            CursorIcon::Default
        };
        screen.window.set_cursor(cursor);
        self.mark_input(None, TouchPhase::Moved, coords);
        let previous = self.ui.mouse.and_then(|p| self.ui.hit(p)).map(|h| h.action);
        if self.ui.feedback.keyboard {
            self.ui.feedback.keyboard = false;
            self.redraw();
        }
        self.ui.mouse = Some(coords);
        if let Some(drag) = self.ui.hud_drag.as_mut().filter(|drag| drag.finger.is_none()) {
            drag.pointer = coords;
            self.redraw();
        } else if let Some(drag) = self.drag {
            if is_field(drag.action) {
                self.place_text(drag.action, coords[0], true);
            } else {
                self.pointer_action(drag.action, false, drag.fraction(coords[0]));
            }
        } else if previous != hit.map(|h| h.action) {
            self.redraw();
        }
    }

    // Observe every contact, without taking control of gestures from the single UI finger.
    fn mark_input(&mut self, id: Option<u64>, phase: TouchPhase, coords: [f32; 2]) {
        let changed = match phase {
            TouchPhase::Started
                if Ui::can_mark_inputs(&self.model)
                    && self.ui.scene.stage_area().is_some_and(|area| area.contains(coords))
                    && self.ui.hit(coords).is_none() =>
            {
                self.ui.input_markers.insert(id, coords);
                true
            }
            TouchPhase::Moved if coords.iter().all(|value| value.is_finite()) => {
                let Some(point) = self.ui.input_markers.get_mut(&id) else {
                    return;
                };
                *point = coords;
                true
            }
            _ => self.ui.input_markers.remove(&id).is_some(),
        };
        if changed {
            self.redraw();
        }
    }

    fn touch(&mut self, id: u64, phase: TouchPhase, coords: [f32; 2]) {
        self.input_seen();
        self.mark_input(Some(id), phase, coords);
        self.ui.feedback.keyboard = false;
        if phase == TouchPhase::Started && self.ui.hits.is_empty() {
            return;
        }
        let over = self.ui.hit(coords);
        if self.hud_touch(id, phase, coords, over) {
            return;
        }
        if phase == TouchPhase::Started && self.finger.is_none() {
            self.drag = None;
            self.ui.chart_drag = None;
            // Keep focus until a tap or scroll is recognized. A cancelled gesture must not
            // hide the active editor or move a notice over the target of a pending tap.
            self.finger = Some(Finger::start(id, self.model.page, coords, over));
        }
        let Some(finger) = self.finger.as_mut().filter(|finger| finger.id == id) else {
            return;
        };
        if finger.page != self.model.page || !coords.iter().all(|x| x.is_finite()) {
            self.cancel_input();
            return;
        }

        let event = finger.update(phase, coords, over, self.ui.scroll_limit > 0.0);
        self.ui.mouse = finger.pending().then_some(coords);
        if matches!(phase, TouchPhase::Cancelled | TouchPhase::Ended) {
            self.finger = None;
            self.ui.mouse = None;
        }
        match event {
            Event::Activate(action, _) if is_field(action) => self.place_text(action, coords[0], false),
            Event::Activate(action, value) => self.pointer_action(action, false, value),
            Event::BlankTap => self.press_background(),
            Event::Scroll(delta) => self.scroll(delta),
            Event::None => self.redraw(),
        }
        match phase {
            TouchPhase::Ended => self.end_drag(),
            TouchPhase::Cancelled => self.ui.chart_drag = None,
            _ => {}
        }
    }

    /// A finger that takes hold of a part of the HUD in the layout editor moves it until it lifts (D819). Returns
    /// whether the touch was the editor's.
    fn hud_touch(&mut self, id: u64, phase: TouchPhase, coords: [f32; 2], over: Option<Hit>) -> bool {
        if let Some(drag) = self.ui.hud_drag {
            if drag.finger != Some(id) {
                return drag.finger.is_some() || phase != TouchPhase::Started;
            }
            match phase {
                TouchPhase::Started => {}
                TouchPhase::Moved => {
                    self.ui.hud_drag = Some(crate::ui::HudDrag {
                        pointer: coords,
                        ..drag
                    });
                    self.redraw();
                }
                TouchPhase::Ended => self.end_drag(),
                TouchPhase::Cancelled => {
                    self.ui.hud_drag = None;
                    self.redraw();
                }
            }
            return true;
        }
        let Some(Hit {
            action: Action::MovePart(part),
            ..
        }) = over
        else {
            return false;
        };
        let Some(area) = self
            .ui
            .hud_box(part)
            .filter(|_| phase == TouchPhase::Started && self.finger.is_none())
        else {
            return false;
        };
        self.ui.hud_drag = Some(crate::ui::HudDrag {
            part,
            grab: [coords[0] - area.x, coords[1] - area.y],
            pointer: coords,
            placed: None,
            finger: Some(id),
            side: None,
        });
        self.redraw();
        true
    }

    fn mouse_button(&mut self, state: ElementState, button: MouseButton) {
        if button == MouseButton::Left && !state.is_pressed() && self.ui.input_markers.remove(&None).is_some() {
            self.redraw();
        }
        // A finger keeps its gesture even if the mouse button that was already down is released.
        if self.finger.is_some() || self.ui.hud_drag.is_some_and(|drag| drag.finger.is_some()) {
            return;
        }
        match (state, button) {
            (ElementState::Pressed, MouseButton::Left | MouseButton::Right) => {
                if button == MouseButton::Left
                    && let Some(point) = self.ui.mouse
                {
                    self.mark_input(None, TouchPhase::Started, point);
                }
                self.press(button == MouseButton::Right || self.modifiers.shift_key());
            }
            (ElementState::Released, MouseButton::Left | MouseButton::Right) => self.end_drag(),
            _ => {}
        }
    }

    fn press(&mut self, reverse: bool) {
        self.input_seen();
        self.ui.feedback.keyboard = false;
        if self.ui.hits.is_empty() {
            return;
        }
        self.drag = None;
        self.ui.chart_drag = None;
        let Some(position) = self.ui.mouse else { return };
        if let Some(hit) = self.ui.hit(position) {
            if is_field(hit.action) {
                self.place_text(hit.action, position[0], false);
                self.drag = Some(hit);
                return;
            }
            if let Action::MovePart(part) = hit.action
                && let Some(area) = self.ui.hud_box(part)
            {
                self.ui.hud_drag = Some(crate::ui::HudDrag {
                    part,
                    grab: [position[0] - area.x, position[1] - area.y],
                    pointer: position,
                    placed: None,
                    finger: None,
                    side: None,
                });
                self.redraw();
                return;
            }
            let value = hit.fraction(position[0]);
            self.drag = value.map(|_| hit);
            self.pointer_action(hit.action, reverse, value);
        } else {
            self.press_background();
        }
    }

    fn press_background(&mut self) {
        self.ui.feedback.cancel_pause();
        self.ui.focus = None;
        self.blur_input();
        self.redraw();
    }

    fn resized(&mut self, size: LogicalSize<f32>) {
        // A new pointer may arrive before RedrawRequested. Retire the old targets immediately
        // and use the new logical viewport for any intervening Tab navigation.
        self.ui.retire_controls();
        self.ui.scene.begin(size.into(), self.ui.scene.clear);
        self.cancel_input();
    }

    fn clear_pointer(&mut self) {
        self.ui.feedback.cancel_pause();
        self.ui.input_markers.clear();
        self.drag = None;
        self.ui.hud_drag = None;
        self.ui.chart_drag = None;
        self.finger = None;
        self.ui.mouse = None;
    }

    fn cancel_input(&mut self) {
        self.clear_pointer();
        self.redraw();
    }

    fn discard_frame(&mut self) {
        // Do not force a redraw while hidden or minimized. The surface or visibility event
        // schedules the next attempt. Keep keyboard focus, but discard unpublished hit targets.
        self.ui.retire_controls();
        self.clear_pointer();
    }

    fn interrupted(&mut self) {
        self.discard_frame();
        if self.model.library.browser.confirming {
            self.ui.focus = None;
        }
        if self.model.backups.confirming {
            self.model.backups.confirming = false;
            self.ui.focus = None;
        }
        if self.model.logs.confirming() {
            self.model.logs.mode = if self.model.logs.mode == LogMode::Clear {
                LogMode::Settings
            } else {
                LogMode::History
            };
            self.ui.focus = None;
        }
        self.blur_input();
        self.model.pause();
        self.modifiers = ModifiersState::empty();
        self.redraw();
    }
}

impl ApplicationHandler for App {
    fn user_event(&mut self, _events: &ActiveEventLoop, (): ()) {
        // Use the regular selection and focus rules even when a result arrived before the first redraw.
        self.poll_model();
    }

    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.screen.is_none()
            && let Err(error) = self.open_window(events)
        {
            self.error = Some(error);
            events.exit();
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.interrupted();
        self.screen = None;
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(screen) = self.screen.as_ref().filter(|s| s.window.id() == id) else {
            return;
        };
        match event {
            WindowEvent::CloseRequested
                if self.model.studio.writing()
                    || self.model.library.writing()
                    || self.model.backups.writing()
                    || self.model.skins.writing() =>
            {
                self.model
                    .tell(self.model.t("写入完成后再关闭", "Finish saving before closing."));
                self.redraw();
            }
            WindowEvent::CloseRequested => {
                self.model.pause();
                if let Err(issue) = self.model.profile.flush() {
                    self.model.tell(issue.message(self.model.settings.language));
                    self.redraw();
                } else {
                    self.model.library.cancel_open();
                    self.cancel_files();
                    events.exit();
                }
            }
            WindowEvent::Resized(size) => self.resized(size.to_logical(screen.window.scale_factor())),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.resized(screen.window.inner_size().to_logical(scale_factor));
            }
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.paint() {
                    self.failure = Cause::Graphics;
                    self.error = Some(error);
                    events.exit();
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::Ime(event) => self.ime(event),
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => {
                if event.state.is_pressed()
                    && let PhysicalKey::Code(code) = event.physical_key
                {
                    self.keyboard(code, event.text.as_deref(), event.repeat);
                }
            }
            WindowEvent::CursorMoved { position, .. } if self.finger.is_none() => self.pointer(position),
            WindowEvent::CursorLeft { .. } => {
                self.ui.input_markers.remove(&None);
                self.ui.mouse = None;
                self.redraw();
            }
            WindowEvent::MouseInput { state, button, .. } => self.mouse_button(state, button),
            WindowEvent::Touch(touch) => {
                let p = touch.location.to_logical::<f32>(screen.window.scale_factor());
                self.touch(touch.id, touch.phase, [p.x, p.y]);
            }
            WindowEvent::MouseWheel { delta, .. } if self.finger.is_none() => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 36.0,
                    MouseScrollDelta::PixelDelta(p) => p.to_logical::<f32>(screen.window.scale_factor()).y,
                };
                self.scroll(-dy);
            }
            WindowEvent::DroppedFile(path) => self.dropped_file(path, Instant::now()),
            WindowEvent::Focused(false) => self.interrupted(),
            WindowEvent::Occluded(hidden) => {
                self.hidden = hidden;
                if hidden {
                    self.interrupted();
                } else {
                    self.redraw();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let now = Instant::now();
        self.poll_drop(now);
        match self.model.profile.poll(now) {
            Ok(true) => self.redraw(),
            Ok(false) => {}
            Err(issue) => {
                self.model.logs.record(LogEvent::SettingsFailed);
                self.model.tell(issue.message(self.model.settings.language));
                self.redraw();
            }
        }
        self.poll_model();
        let mut wake = self.dropped;
        let mut before = |time| wake = Some(wake.map_or(time, |earlier| earlier.min(time)));
        if let Some(at) = self.poll_loading(now) {
            before(at);
        }
        if let Some(time) = self.model.profile.wake() {
            before(time);
        }
        if self.model.studio.task().is_some()
            || self.model.backups.task().is_some()
            || self.model.outputs.busy()
            || self.model.calibration.checking()
            || self.model.artwork.busy()
            || self.model.layout_busy()
            || self.model.skins.busy()
            || self.model.library.busy()
            || self.model.logs.busy()
            || self.model.song.as_ref().is_some_and(|s| s.scanning())
        {
            before(now + WORKER_POLL);
        }
        if let Some((_, expiry)) = self.model.notice {
            before(self.model.origin + Duration::from_secs_f64(expiry.at));
        }
        if self.screen.is_some()
            && !self.hidden
            && !self.ui.scene.size.contains(&0.0)
            && let Some(show_at) = self.ui.feedback.wake_at()
        {
            let due = self.model.origin + Duration::from_secs_f64(show_at);
            if now < due {
                before(due);
            } else {
                self.redraw();
            }
        }
        // Draw one final frame at a natural end before sleeping on input.
        if self.screen.is_some() && self.wants_animation_frame() {
            if self.next_frame <= now {
                self.redraw();
            } else {
                before(self.next_frame);
            }
        }
        events.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

#[cfg(test)]
mod tests;
