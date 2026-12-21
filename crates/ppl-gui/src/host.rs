//! Thread-safe GUI Host implementing `ppl_vm::Host`.
//!
//! Bridges the background VM execution thread and the main window event loop.

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ppl_graphics::Grob;
use ppl_graphics::text::render_terminal;
use ppl_vm::error::{ErrorKind, RuntimeError};
use ppl_vm::host::{Dialog, DialogResult, Host, MouseContact, MouseKind, MouseState, Touch};

pub use crate::dialog::KeyPress;
use crate::dialog::{DialogEvent, make_dialog};

pub type RedrawCallback = Box<dyn Fn() + Send + Sync + 'static>;

/// Upper bound for a single condvar wait. Every blocking wait re-checks the
/// interrupt flag at least this often, so a missed notification can delay a
/// cancel by at most this long instead of hanging forever.
const WAIT_SLICE: Duration = Duration::from_millis(100);

/// Locks a mutex, recovering the data if another thread panicked with it.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct CalculatorViewRequest {
    pub request: ppl_vm::host::CalculatorView,
    pub reply: std::sync::mpsc::Sender<Result<ppl_vm::host::CalculatorViewOutcome, String>>,
    pub context: Option<ppl_vm::SessionSnapshot>,
    pub await_plot: bool,
    /// The creating execution, not the keyboard/dialog input generation.
    pub epoch: u64,
}
pub struct AppVariableRequest {
    pub request: ppl_vm::host::AppVariableRequest,
    pub context: ppl_vm::SessionSnapshot,
    pub reply: std::sync::mpsc::Sender<Result<ppl_vm::PortableValue, RuntimeError>>,
    pub epoch: u64,
    pub cancelled: Arc<AtomicBool>,
}
struct AppRequestGuard(Arc<AtomicBool>);
impl Drop for AppRequestGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Shared state between the VM worker thread and the GUI window thread.
pub struct GuiSharedState {
    pub app_variable_service: AtomicBool,
    pub app_variables: Mutex<VecDeque<AppVariableRequest>>,
    pub calculator_views: Mutex<VecDeque<CalculatorViewRequest>>,
    /// Installed, validated fonts selected for subsequent Native operations.
    /// Each worker snapshots the selection before executing its first command.
    pub prime_fonts: Mutex<Option<Arc<ppl_graphics::text::prime::PrimeFonts>>>,
    /// Currently presented framebuffer (G0 or terminal).
    pub screen: Mutex<Grob>,
    /// Monotonically increasing counter bumped on each present.
    pub screen_generation: AtomicU64,
    /// Actual program output requested during the current operation.
    pub output_requested: AtomicBool,
    pub input_epoch: AtomicU64,
    /// Execution ownership is independent of keyboard/dialog focus changes.
    pub operation_epoch: AtomicU64,
    pub active_dialog: Mutex<Option<Dialog>>,
    dialog_events: Mutex<VecDeque<DialogEvent>>,
    dialog_clipboard: Mutex<Option<String>>,
    /// FIFO queue for `GETKEY`, `WAIT` and dialogs. Entries without an HP
    /// key code (a typed character only) are skipped by `GETKEY`/`WAIT`.
    pub key_queue: Mutex<VecDeque<KeyPress>>,
    /// Set of currently pressed keys for `ISKEYDOWN`.
    pub held_keys: Mutex<HashSet<i64>>,
    /// Condvar to wake the worker thread when keys or events arrive. It is
    /// only ever waited on together with `key_queue`.
    pub key_condvar: Condvar,
    /// Current mouse/touch state.
    pub touch_pos: Mutex<Option<Touch>>,
    /// Both pointer packets are read atomically; GUI mouse input owns pointer0.
    mouse: Mutex<Result<MouseState, ()>>,
    /// Terminal output history.
    pub terminal_lines: Mutex<Vec<String>>,
    /// Interruption flag for clean worker cancellation.
    pub interrupt: Arc<AtomicBool>,
    /// Optional callback to notify event loop to redraw.
    pub redraw_callback: Mutex<Option<RedrawCallback>>,
    /// Start instant for virtual clock.
    pub start_time: Instant,
}

/// Type alias bridging IDE host state and GUI host state.
pub type IdeSharedState = GuiSharedState;

impl Default for GuiSharedState {
    fn default() -> Self {
        Self::new()
    }
}

impl GuiSharedState {
    pub fn new() -> Self {
        Self {
            app_variable_service: AtomicBool::new(false),
            app_variables: Mutex::new(VecDeque::new()),
            calculator_views: Mutex::new(VecDeque::new()),
            prime_fonts: Mutex::new(None),
            screen: Mutex::new(Grob::screen()),
            screen_generation: AtomicU64::new(0),
            output_requested: AtomicBool::new(false),
            input_epoch: AtomicU64::new(0),
            operation_epoch: AtomicU64::new(0),
            active_dialog: Mutex::new(None),
            dialog_events: Mutex::new(VecDeque::new()),
            dialog_clipboard: Mutex::new(None),
            key_queue: Mutex::new(VecDeque::new()),
            held_keys: Mutex::new(HashSet::new()),
            key_condvar: Condvar::new(),
            touch_pos: Mutex::new(None),
            mouse: Mutex::new(Ok(MouseState::default())),
            terminal_lines: Mutex::new(Vec::new()),
            interrupt: Arc::new(AtomicBool::new(false)),
            redraw_callback: Mutex::new(None),
            start_time: Instant::now(),
        }
    }

    /// Sets the redraw notification callback.
    pub fn set_redraw_callback<F>(&self, cb: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        *lock(&self.redraw_callback) = Some(Box::new(cb));
    }

    /// Calls the redraw callback, if any.
    pub fn notify_redraw(&self) {
        if let Some(cb) = lock(&self.redraw_callback).as_ref() {
            cb();
        }
    }

    /// Feeds an HP keypress from the GUI into the key queue.
    pub fn push_key(&self, key: i64) {
        self.push_key_press(KeyPress::code(key));
    }

    /// Feeds a key event (HP code and/or typed character) into the queue.
    pub fn push_key_press(&self, press: KeyPress) {
        if lock(&self.active_dialog).is_some() {
            self.push_dialog_event(DialogEvent::Key(press));
        } else {
            lock(&self.key_queue).push_back(press);
            self.key_condvar.notify_all();
        }
    }

    /// Queue a modal edit/tap without touching the UI-owned state machine.
    pub fn push_dialog_event(&self, event: DialogEvent) {
        let _queue = lock(&self.key_queue);
        lock(&self.dialog_events).push_back(event);
        self.key_condvar.notify_all();
    }
    /// The modal events queued so far, for tests without a worker.
    #[cfg(test)]
    pub(crate) fn take_dialog_events(&self) -> Vec<DialogEvent> {
        lock(&self.dialog_events).drain(..).collect()
    }
    pub fn publish_clipboard(&self, text: String) {
        *lock(&self.dialog_clipboard) = Some(text);
        self.notify_redraw();
    }
    pub fn take_dialog_clipboard(&self) -> Option<String> {
        lock(&self.dialog_clipboard).take()
    }
    fn wait_dialog_event(&self) -> Result<DialogEvent, RuntimeError> {
        let mut keys = lock(&self.key_queue);
        loop {
            if self.is_interrupted() {
                return Err(RuntimeError::kind(ErrorKind::Interrupted));
            }
            if let Some(key) = keys.pop_front() {
                return Ok(DialogEvent::Key(key));
            }
            if let Some(event) = lock(&self.dialog_events).pop_front() {
                return Ok(event);
            }
            keys = self
                .key_condvar
                .wait_timeout(keys, WAIT_SLICE)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// Updates the pressed/released state of a key.
    pub fn set_key_down(&self, key: i64, down: bool) {
        {
            let mut set = lock(&self.held_keys);
            if down {
                set.insert(key);
            } else {
                set.remove(&key);
            }
        }
        self.key_condvar.notify_all();
    }

    /// Checks if a key is currently held down.
    pub fn is_key_down(&self, key: i64) -> bool {
        lock(&self.held_keys).contains(&key)
    }

    /// Clears all currently held keys (called on focus loss).
    pub fn clear_held_keys(&self) {
        {
            let mut set = lock(&self.held_keys);
            set.clear();
        }
        self.key_condvar.notify_all();
    }

    /// Updates the touch/mouse position.
    pub fn set_touch(&self, touch: Option<Touch>) {
        let mut packet = lock(&self.mouse);
        *packet = match touch {
            None => Ok(MouseState::default()),
            Some(touch) => match (i16::try_from(touch.x), i16::try_from(touch.y)) {
                (Ok(x), Ok(y)) => {
                    let previous = packet.as_ref().ok().and_then(|state| state.pointers[0]);
                    let contact = match previous {
                        Some(previous) => MouseContact {
                            x,
                            y,
                            kind: if previous.x == x && previous.y == y {
                                previous.kind
                            } else {
                                MouseKind::Drag
                            },
                            ..previous
                        },
                        None => MouseContact {
                            x,
                            y,
                            origin_x: x,
                            origin_y: y,
                            kind: MouseKind::New,
                        },
                    };
                    Ok(MouseState {
                        pointers: [Some(contact), None],
                    })
                }
                _ => Err(()),
            },
        };
        *lock(&self.touch_pos) = touch;
    }

    /// Requests immediate interruption of the VM.
    ///
    /// The flag is set while holding `key_queue`, the mutex every waiter
    /// checks the flag under; a waiter is therefore either before its check
    /// (and sees the flag) or already parked in `wait` (and gets the
    /// notification). Without the lock the store and notify could both land
    /// between a waiter's check and its `wait`, losing the wakeup.
    pub fn interrupt(&self) {
        self.operation_epoch.fetch_add(1, Ordering::AcqRel);
        lock(&self.app_variables).clear();
        {
            let _guard = lock(&self.key_queue);
            self.interrupt.store(true, Ordering::SeqCst);
        }
        self.key_condvar.notify_all();
    }

    pub fn is_interrupted(&self) -> bool {
        self.interrupt.load(Ordering::SeqCst)
    }

    /// Resets the interruption flag to false before starting a new run or restarting.
    pub fn reset_interrupt(&self) {
        let _guard = lock(&self.key_queue);
        self.interrupt.store(false, Ordering::SeqCst);
    }

    /// Resets all ephemeral execution state (interrupt flag, terminal lines, key queue,
    /// held keys, touch state) before starting a new run or restarting.
    pub fn reset_for_run(&self) {
        self.operation_epoch.fetch_add(1, Ordering::AcqRel);
        lock(&self.app_variables).clear();
        self.input_epoch.fetch_add(1, Ordering::SeqCst);
        self.reset_interrupt();
        self.output_requested.store(false, Ordering::Release);
        lock(&self.terminal_lines).clear();
        lock(&self.key_queue).clear();
        lock(&self.dialog_events).clear();
        self.clear_held_keys();
        self.set_touch(None);
    }

    /// Fetches a clone of the current screen.
    pub fn get_frame(&self) -> Grob {
        lock(&self.screen).clone()
    }

    /// Blocks until a key event accepted by `accept` arrives (events it
    /// rejects are dropped), the optional `deadline` passes (`Ok(None)`), or
    /// the worker is interrupted.
    pub fn wait_press(
        &self,
        deadline: Option<Instant>,
        accept: impl Fn(&KeyPress) -> bool,
    ) -> Result<Option<KeyPress>, RuntimeError> {
        let mut queue = lock(&self.key_queue);
        loop {
            if self.is_interrupted() {
                return Err(RuntimeError::kind(ErrorKind::Interrupted));
            }
            while let Some(press) = queue.pop_front() {
                if accept(&press) {
                    return Ok(Some(press));
                }
            }
            let slice = match deadline {
                Some(dl) => {
                    let now = Instant::now();
                    if now >= dl {
                        return Ok(None);
                    }
                    (dl - now).min(WAIT_SLICE)
                }
                None => WAIT_SLICE,
            };
            queue = self
                .key_condvar
                .wait_timeout(queue, slice)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

/// The GUI Host given to `ppl_vm::Machine`.
pub struct GuiHost {
    state: Arc<GuiSharedState>,
    operation_epoch: u64,
    /// Also write `PRINT` output to stdout (like `ppl run`).
    echo: bool,
    decimal_worksheet_reads: bool,
}

impl GuiHost {
    pub fn new(state: Arc<GuiSharedState>) -> Self {
        let operation_epoch = state.operation_epoch.load(Ordering::Acquire);
        Self {
            state,
            operation_epoch,
            echo: false,
            decimal_worksheet_reads: false,
        }
    }

    pub(crate) fn with_decimal_worksheet_reads(mut self, enabled: bool) -> Self {
        self.decimal_worksheet_reads = enabled;
        self
    }

    /// Echo `PRINT` output to stdout as well as the emulated terminal.
    pub fn with_echo(mut self, echo: bool) -> Self {
        self.echo = echo;
        self
    }

    pub fn state(&self) -> &Arc<GuiSharedState> {
        &self.state
    }

    fn check_interrupt(&self) -> Result<(), RuntimeError> {
        if self.state.is_interrupted() {
            Err(RuntimeError::kind(ErrorKind::Interrupted))
        } else {
            Ok(())
        }
    }
}

impl Host for GuiHost {
    fn app_variable_with_context(
        &mut self,
        request: ppl_vm::host::AppVariableRequest,
        context: ppl_vm::SessionSnapshot,
    ) -> Result<ppl_vm::PortableValue, RuntimeError> {
        if !self.state.app_variable_service.load(Ordering::Acquire) {
            return Err(RuntimeError::new(
                ErrorKind::Unsupported,
                "This calculator window does not provide worksheet application services",
            ));
        }
        self.check_interrupt()?;
        if self.operation_epoch != self.state.operation_epoch.load(Ordering::Acquire) {
            return Err(RuntimeError::kind(ErrorKind::Interrupted));
        }
        let decimal =
            self.decimal_worksheet_reads && request.app == "Spreadsheet" && request.value.is_none();
        let (tx, rx) = std::sync::mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let _guard = AppRequestGuard(cancelled.clone());
        lock(&self.state.app_variables).push_back(AppVariableRequest {
            request,
            context,
            reply: tx,
            epoch: self.operation_epoch,
            cancelled,
        });
        self.state.notify_redraw();
        loop {
            self.check_interrupt()?;
            if self.operation_epoch != self.state.operation_epoch.load(Ordering::Acquire) {
                return Err(RuntimeError::kind(ErrorKind::Interrupted));
            }
            match rx.recv_timeout(WAIT_SLICE) {
                Ok(result) => {
                    return result.map(|value| match value {
                        // The standalone CAS value read projects the cell's
                        // numeric result. The stored expression stays exact.
                        ppl_vm::PortableValue::Real(real) if decimal && !real.is_integer() => {
                            ppl_vm::PortableValue::Real(real.decimal())
                        }
                        value => value,
                    });
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => {
                    return Err(RuntimeError::new(
                        ErrorKind::Interrupted,
                        "Application request cancelled",
                    ));
                }
            }
        }
    }
    fn calculator_view(
        &mut self,
        request: ppl_vm::host::CalculatorView,
    ) -> Result<bool, RuntimeError> {
        self.request_calculator_view(request, None)
            .map(|outcome| outcome.changed)
    }
    fn calculator_view_with_context(
        &mut self,
        request: ppl_vm::host::CalculatorView,
        context: ppl_vm::SessionSnapshot,
    ) -> Result<ppl_vm::host::CalculatorViewOutcome, RuntimeError> {
        self.request_calculator_view(request, Some(context))
    }
    fn print(&mut self, text: &str) {
        if self.echo {
            use std::io::Write;
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{text}");
            let _ = out.flush();
        }
        lock(&self.state.terminal_lines).push(text.to_string());
        self.state.notify_redraw();
    }

    fn clear_terminal(&mut self) {
        lock(&self.state.terminal_lines).clear();
    }

    fn output_requested(&mut self) {
        self.state.output_requested.store(true, Ordering::Release);
    }
    fn present(&mut self, screen: &Grob, terminal: Option<&[String]>) {
        let frame = if let Some(lines) = terminal {
            render_terminal(lines)
        } else {
            screen.clone()
        };
        *lock(&self.state.screen) = frame;
        self.state.screen_generation.fetch_add(1, Ordering::Release);
        self.state.notify_redraw();
    }

    fn poll_key(&mut self) -> Result<Option<i64>, RuntimeError> {
        self.check_interrupt()?;
        let mut q = lock(&self.state.key_queue);
        while let Some(press) = q.pop_front() {
            if press.code.is_some() {
                return Ok(press.code);
            }
        }
        Ok(None)
    }

    fn is_key_down(&mut self, key: i64) -> Result<bool, RuntimeError> {
        self.check_interrupt()?;
        Ok(lock(&self.state.held_keys).contains(&key))
    }

    fn wait_key(&mut self, timeout_s: Option<f64>) -> Result<Option<i64>, RuntimeError> {
        let deadline = timeout_s.map(|s| Instant::now() + Duration::from_secs_f64(s.max(0.0)));
        Ok(self
            .state
            .wait_press(deadline, |p| p.code.is_some())?
            .and_then(|p| p.code))
    }

    fn sleep(&mut self, seconds: f64) -> Result<(), RuntimeError> {
        self.check_interrupt()?;
        if seconds <= 0.0 || !seconds.is_finite() {
            return Ok(());
        }
        let target = Instant::now() + Duration::from_secs_f64(seconds);
        // Wait on the condvar's own mutex (std requires one mutex per
        // condvar); key presses wake us early, so loop until the target.
        let mut guard = lock(&self.state.key_queue);
        loop {
            if self.state.is_interrupted() {
                return Err(RuntimeError::kind(ErrorKind::Interrupted));
            }
            let now = Instant::now();
            if now >= target {
                return Ok(());
            }
            let chunk = (target - now).min(WAIT_SLICE);
            guard = self
                .state
                .key_condvar
                .wait_timeout(guard, chunk)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    fn mouse_state(&mut self) -> Result<MouseState, RuntimeError> {
        self.check_interrupt()?;
        lock(&self.state.mouse).as_ref().copied().map_err(|()| {
            RuntimeError::new(
                ErrorKind::InvalidInput,
                "Pointer coordinates exceed signed16-bit range",
            )
        })
    }

    fn touch(&mut self) -> Result<Option<Touch>, RuntimeError> {
        self.check_interrupt()?;
        Ok(*lock(&self.state.touch_pos))
    }

    fn dialog(&mut self, dialog: &Dialog, screen: &Grob) -> Result<DialogResult, RuntimeError> {
        self.check_interrupt()?;
        struct ActiveDialog(std::sync::Arc<GuiSharedState>);
        impl Drop for ActiveDialog {
            fn drop(&mut self) {
                *lock(&self.0.active_dialog) = None;
                lock(&self.0.dialog_events).retain(|event| matches!(event, DialogEvent::Key(_)));
                self.0.input_epoch.fetch_add(1, Ordering::AcqRel);
            }
        }
        self.state.input_epoch.fetch_add(1, Ordering::AcqRel);
        *lock(&self.state.active_dialog) = Some(dialog.clone());
        let _active = ActiveDialog(self.state.clone());
        let mut modal = make_dialog(dialog);
        let result = loop {
            self.present(&modal.render(screen), None);
            let event = match self.state.wait_dialog_event() {
                Ok(event) => event,
                Err(error) => {
                    self.present(screen, None);
                    return Err(error);
                }
            };
            if matches!(event, DialogEvent::Copy | DialogEvent::Cut) {
                if let Some(text) = modal.clipboard(matches!(event, DialogEvent::Cut)) {
                    *lock(&self.state.dialog_clipboard) = Some(text);
                    self.state.notify_redraw();
                }
                continue;
            }
            if let Some(r) = modal.event(event) {
                break r;
            }
        };
        // Restore the program's screen.
        self.present(screen, None);
        Ok(result)
    }

    fn now_ms(&mut self) -> f64 {
        self.state.start_time.elapsed().as_secs_f64() * 1000.0
    }

    fn local_time(&mut self) -> (i64, i64, i64, i64, i64, f64) {
        breakdown_system_time(SystemTime::now())
    }

    fn interrupt_flag(&self) -> Option<Arc<AtomicBool>> {
        Some(self.state.interrupt.clone())
    }
}

/// Exact breakdown of SystemTime into (year, month, day, hour, minute, second).
fn breakdown_system_time(st: SystemTime) -> (i64, i64, i64, i64, i64, f64) {
    let dur = st.duration_since(UNIX_EPOCH).unwrap_or_default();
    let total_secs = dur.as_secs();
    let subsec = dur.subsec_nanos() as f64 / 1_000_000_000.0;

    let sec_in_day = total_secs % 86400;
    let hour = (sec_in_day / 3600) as i64;
    let minute = ((sec_in_day % 3600) / 60) as i64;
    let second = (sec_in_day % 60) as f64 + subsec;

    // Days since Jan 1 1970
    let mut days = (total_secs / 86400) as i64;

    // Howard Hinnant's civil day algorithm
    days += 719468;
    let era = if days >= 0 { days } else { days - 146096 } / 146097;
    let doe = (days - era * 146097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as i64;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as i64;
    let year = if m <= 2 { y + 1 } else { y };

    (year, m, d, hour, minute, second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gui_shared_state_key_queue() {
        let state = Arc::new(GuiSharedState::new());
        let mut host = GuiHost::new(state.clone());

        assert_eq!(host.poll_key().unwrap(), None);

        state.push_key(30);
        state.push_key(4);

        assert_eq!(host.poll_key().unwrap(), Some(30));
        assert_eq!(host.poll_key().unwrap(), Some(4));
        assert_eq!(host.poll_key().unwrap(), None);
    }

    #[test]
    fn test_gui_shared_state_is_key_down() {
        let state = Arc::new(GuiSharedState::new());
        let mut host = GuiHost::new(state.clone());

        assert!(!host.is_key_down(4).unwrap());
        state.set_key_down(4, true);
        assert!(host.is_key_down(4).unwrap());
        state.set_key_down(4, false);
        assert!(!host.is_key_down(4).unwrap());
    }

    #[test]
    fn test_gui_shared_state_touch() {
        let state = Arc::new(GuiSharedState::new());
        let mut host = GuiHost::new(state.clone());

        assert_eq!(host.touch().unwrap(), None);
        state.set_touch(Some(Touch { x: 100, y: 150 }));
        assert_eq!(host.touch().unwrap(), Some(Touch { x: 100, y: 150 }));
    }

    #[test]
    fn gui_pointer_packets_keep_origins_through_moves_and_clear_on_release_or_reset() {
        let state = Arc::new(GuiSharedState::new());
        let mut host = GuiHost::new(state.clone());
        assert_eq!(host.mouse_state().unwrap(), MouseState::default());
        state.set_touch(Some(Touch { x: 100, y: 50 }));
        let down = MouseContact {
            x: 100,
            y: 50,
            origin_x: 100,
            origin_y: 50,
            kind: MouseKind::New,
        };
        assert_eq!(host.mouse_state().unwrap().pointers, [Some(down), None]);
        state.set_touch(Some(Touch { x: 100, y: 50 }));
        assert_eq!(host.mouse_state().unwrap().pointers[0], Some(down));
        state.set_touch(Some(Touch { x: 120, y: 70 }));
        let drag = MouseContact {
            x: 120,
            y: 70,
            kind: MouseKind::Drag,
            ..down
        };
        assert_eq!(host.mouse_state().unwrap().pointers[0], Some(drag));
        state.set_touch(Some(Touch { x: 120, y: 70 }));
        assert_eq!(host.mouse_state().unwrap().pointers[0], Some(drag));
        state.set_touch(Some(Touch { x: 100, y: 50 }));
        assert_eq!(
            host.mouse_state().unwrap().pointers[0],
            Some(MouseContact {
                kind: MouseKind::Drag,
                ..down
            })
        );
        state.set_touch(None);
        assert_eq!(host.mouse_state().unwrap(), MouseState::default());
        state.set_touch(Some(Touch { x: 30, y: 40 }));
        assert_eq!(
            host.mouse_state().unwrap().pointers[0],
            Some(MouseContact {
                x: 30,
                y: 40,
                origin_x: 30,
                origin_y: 40,
                kind: MouseKind::New
            })
        );
        state.reset_for_run();
        assert_eq!(host.mouse_state().unwrap(), MouseState::default());
        state.set_touch(Some(Touch { x: i64::MAX, y: 40 }));
        assert_eq!(
            host.mouse_state().unwrap_err().kind,
            ErrorKind::InvalidInput
        );
        state.set_touch(None);
        assert_eq!(host.mouse_state().unwrap(), MouseState::default());
        state.interrupt();
        assert_eq!(host.mouse_state().unwrap_err().kind, ErrorKind::Interrupted);
    }
    #[test]
    fn test_gui_shared_state_interrupt() {
        let state = Arc::new(GuiSharedState::new());
        let mut host = GuiHost::new(state.clone());

        assert!(host.sleep(0.01).is_ok());

        state.interrupt();
        assert!(matches!(
            host.poll_key().unwrap_err().kind,
            ErrorKind::Interrupted
        ));
        assert!(matches!(
            host.wait_key(Some(1.0)).unwrap_err().kind,
            ErrorKind::Interrupted
        ));
        assert!(matches!(
            host.sleep(1.0).unwrap_err().kind,
            ErrorKind::Interrupted
        ));
    }

    #[test]
    fn test_wait_key_timeout() {
        let state = Arc::new(GuiSharedState::new());
        let mut host = GuiHost::new(state);

        let t0 = Instant::now();
        let res = host.wait_key(Some(0.02)).unwrap();
        assert_eq!(res, None);
        assert!(t0.elapsed() >= Duration::from_millis(15));
    }

    /// Regression test for the close-hang race: `interrupt()` must wake a
    /// worker blocked in `wait_key(None)` promptly, every time.
    #[test]
    fn test_interrupt_wakes_blocked_wait_key_repeatedly() {
        for i in 0..500 {
            let state = Arc::new(GuiSharedState::new());
            let worker_state = state.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            let handle = std::thread::spawn(move || {
                let mut host = GuiHost::new(worker_state);
                let _ = tx.send(host.wait_key(None));
            });
            // Vary the timing so the interrupt sometimes lands before the
            // wait starts, sometimes right around the check, sometimes later.
            if i % 3 == 1 {
                std::thread::yield_now();
            } else if i % 3 == 2 {
                std::thread::sleep(Duration::from_micros(50));
            }
            let t0 = Instant::now();
            state.interrupt();
            let res = rx
                .recv_timeout(Duration::from_millis(200))
                .unwrap_or_else(|_| panic!("iteration {i}: wait_key did not wake within 200 ms"));
            assert!(t0.elapsed() < ppl_diag::testing::scaled(Duration::from_millis(200)));
            assert!(matches!(res.unwrap_err().kind, ErrorKind::Interrupted));
            handle.join().unwrap();
        }
    }

    /// Deterministic check of the wakeup protocol: a waiter holds
    /// `key_queue` from its flag check until it parks in `wait`, so
    /// `interrupt()` must not be able to set the flag (and notify) inside
    /// that window. Simulate the window by holding the lock.
    #[test]
    fn test_interrupt_serialises_with_waiters_lock() {
        let state = Arc::new(GuiSharedState::new());
        let guard = state.key_queue.lock().unwrap();
        let s2 = state.clone();
        let t = std::thread::spawn(move || s2.interrupt());
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            !state.is_interrupted(),
            "interrupt() published the flag without taking the waiter's lock (lost wakeup)"
        );
        drop(guard);
        t.join().unwrap();
        assert!(state.is_interrupted());
    }

    #[test]
    fn test_interrupt_wakes_sleep_and_dialog() {
        let state = Arc::new(GuiSharedState::new());
        let s2 = state.clone();
        let sleeper = std::thread::spawn(move || GuiHost::new(s2).sleep(30.0));
        let s3 = state.clone();
        let dialog = std::thread::spawn(move || {
            GuiHost::new(s3).dialog(&Dialog::Message { text: "x".into() }, &Grob::screen())
        });
        std::thread::sleep(Duration::from_millis(20));
        let t0 = Instant::now();
        state.interrupt();
        assert!(matches!(
            sleeper.join().unwrap().unwrap_err().kind,
            ErrorKind::Interrupted
        ));
        assert!(matches!(
            dialog.join().unwrap().unwrap_err().kind,
            ErrorKind::Interrupted
        ));
        assert!(t0.elapsed() < ppl_diag::testing::scaled(Duration::from_millis(500)));
    }

    #[test]
    fn test_sleep_survives_key_presses() {
        let state = Arc::new(GuiSharedState::new());
        let mut host = GuiHost::new(state.clone());
        state.push_key(30);
        let t0 = Instant::now();
        host.sleep(0.05).unwrap();
        assert!(t0.elapsed() >= Duration::from_millis(45));
        // The key is still queued for the program.
        assert_eq!(host.poll_key().unwrap(), Some(30));
    }

    #[test]
    fn test_char_only_events_are_invisible_to_getkey() {
        let state = Arc::new(GuiSharedState::new());
        let mut host = GuiHost::new(state.clone());
        state.push_key_press(KeyPress::with_char(None, 'q'));
        assert_eq!(host.poll_key().unwrap(), None);
        state.push_key_press(KeyPress::with_char(None, 'q'));
        state.push_key_press(KeyPress::with_char(Some(38), '5'));
        assert_eq!(host.wait_key(Some(1.0)).unwrap(), Some(38));
    }

    fn input_dialog(current: &str, string_only: bool) -> Dialog {
        Dialog::Input {
            report_edits: false,
            title: "T".into(),
            fields: vec![ppl_vm::host::InputField {
                label: "A".into(),
                help: String::new(),
                current: current.into(),
                string_only,
                control: ppl_vm::host::InputControl::Edit,
                reset_text: None,
                position: None,
                page_title: None,
            }],
            error: None,
            focus: 0,
        }
    }

    /// Runs one INPUT dialog on a worker thread, feeds `keys` from the
    /// "UI" side and returns the dialog result.
    fn drive_input(dialog: Dialog, keys: Vec<KeyPress>) -> DialogResult {
        let state = Arc::new(GuiSharedState::new());
        let s2 = state.clone();
        let worker = std::thread::spawn(move || GuiHost::new(s2).dialog(&dialog, &Grob::screen()));
        let gen0 = state.screen_generation.load(Ordering::Acquire);
        for k in keys {
            state.push_key_press(k);
        }
        let r = worker.join().unwrap().unwrap();
        // The dialog was drawn and the screen restored afterwards.
        assert!(state.screen_generation.load(Ordering::Acquire) > gen0);
        ppl_graphics::assert_same_pixels(
            &state.get_frame(),
            &Grob::screen(),
            &ppl_diag::testing::artifacts_dir("dialog-restores-the-screen"),
        );
        r
    }

    #[test]
    fn test_matrix_dialog_through_worker_host_restores_screen() {
        let matrix = ppl_vm::host::MatrixDialog {
            title: "M1".into(),
            row_headers: vec![],
            column_headers: vec![],
            rows: 1,
            cols: 2,
            vector: false,
            cells: vec!["1".into(), "2".into()],
            read_only: false,
            error: None,
            focus: 0,
        };
        assert_eq!(
            drive_input(
                Dialog::Matrix(matrix.clone()),
                vec![
                    KeyPress::with_char(None, '9'),
                    KeyPress::code(crate::keymap::KEY_ENTER),
                    KeyPress::code(crate::keymap::KEY_MENU),
                ]
            ),
            DialogResult::Entered(vec!["9".into(), "2".into()])
        );
        assert_eq!(
            drive_input(
                Dialog::Matrix(matrix),
                vec![KeyPress::code(crate::keymap::KEY_ESC)]
            ),
            DialogResult::Cancelled
        );
    }

    #[test]
    fn test_input_dialog_through_host() {
        let keys = vec![
            KeyPress::with_char(None, '4'),
            KeyPress::with_char(None, '2'),
            KeyPress::code(crate::keymap::KEY_ENTER),
        ];
        assert_eq!(
            drive_input(input_dialog("1", false), keys),
            DialogResult::Entered(vec!["42".into()])
        );
    }

    #[test]
    fn test_input_dialog_string_field_and_escape() {
        let mut keys: Vec<KeyPress> = "FF".chars().map(|c| KeyPress::with_char(None, c)).collect();
        keys.push(KeyPress::code(crate::keymap::KEY_ENTER));
        assert_eq!(
            drive_input(input_dialog("", true), keys),
            DialogResult::Entered(vec!["FF".into()])
        );
        let keys = vec![
            KeyPress::with_char(None, 'A'),
            KeyPress::code(crate::keymap::KEY_ESC),
        ];
        assert_eq!(
            drive_input(input_dialog("", true), keys),
            DialogResult::Cancelled
        );
    }

    #[test]
    fn test_choose_dialog_through_host_ignores_unknown_keys() {
        let state = Arc::new(GuiSharedState::new());
        let s2 = state.clone();
        let worker = std::thread::spawn(move || {
            GuiHost::new(s2).dialog(
                &Dialog::Choose {
                    title: "T".into(),
                    items: vec!["a".into(), "b".into()],
                    current: 1,
                },
                &Grob::screen(),
            )
        });
        state.push_key(crate::keymap::KEY_PLUS); // ignored
        state.push_key(crate::keymap::KEY_9); // out of range: ignored
        state.push_key(crate::keymap::KEY_DOWN);
        state.push_key(crate::keymap::KEY_ENTER);
        assert_eq!(worker.join().unwrap().unwrap(), DialogResult::Chosen(2));
    }

    #[test]
    fn test_breakdown_system_time() {
        // Test unix epoch
        let (y, m, d, h, mi, s) = breakdown_system_time(UNIX_EPOCH);
        assert_eq!((y, m, d, h, mi), (1970, 1, 1, 0, 0));
        assert_eq!(s, 0.0);

        // Test current time sanity
        let (y, m, d, _, _, _) = breakdown_system_time(SystemTime::now());
        assert!(y >= 2026);
        assert!((1..=12).contains(&m));
        assert!((1..=31).contains(&d));
    }

    #[test]
    fn test_reset_interrupt_and_reset_for_run() {
        let state = Arc::new(GuiSharedState::new());
        state.interrupt();
        assert!(state.is_interrupted());

        state.reset_interrupt();
        assert!(!state.is_interrupted());

        state.interrupt();
        lock(&state.terminal_lines).push("out".into());
        state.push_key(42);
        state.set_key_down(42, true);
        state.set_touch(Some(Touch { x: 10, y: 20 }));
        assert!(state.is_interrupted());
        assert_eq!(lock(&state.terminal_lines).len(), 1);
        assert!(!lock(&state.key_queue).is_empty());
        assert!(state.is_key_down(42));
        assert!(lock(&state.touch_pos).is_some());

        state.reset_for_run();
        assert!(!state.is_interrupted());
        assert!(lock(&state.terminal_lines).is_empty());
        assert!(lock(&state.key_queue).is_empty());
        assert!(!state.is_key_down(42));
        assert!(lock(&state.touch_pos).is_none());
    }
}

#[cfg(test)]
mod modal_integration_tests {
    use super::*;
    use crate::dialog::DialogEvent;
    use crate::ide::native::expression::EditCommand;
    use std::rc::Rc;

    fn execute(source: &str, events: Vec<DialogEvent>) -> String {
        let shared = Arc::new(GuiSharedState::new());
        let worker_shared = shared.clone();
        let source = source.to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let file = ppl_syntax::SourceFile::new("<modal integration>", source);
            let (program, diagnostics) = ppl_compiler::compile_source(&file, &Default::default());
            assert!(!diagnostics.has_errors(), "{diagnostics:?}");
            let mut machine = ppl_vm::Machine::new(
                Rc::new(program.unwrap()),
                Box::new(GuiHost::new(worker_shared)),
                Default::default(),
                ppl_vm::Limits {
                    max_steps: Some(100_000),
                    ..Default::default()
                },
            );
            let result = machine
                .call_function("TEST", vec![])
                .map(|v| v.display(machine.settings.format()));
            tx.send(result).unwrap();
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        while lock(&shared.active_dialog).is_none() {
            assert!(Instant::now() < deadline, "modal did not open");
            std::thread::sleep(Duration::from_millis(1));
        }
        for event in events {
            shared.push_dialog_event(event);
        }
        let result = match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(result) => result.unwrap(),
            Err(error) => {
                shared.interrupt();
                worker.join().unwrap();
                panic!("modal did not finish: {error}")
            }
        };
        worker.join().unwrap();
        assert!(lock(&shared.active_dialog).is_none());
        assert!(lock(&shared.dialog_events).is_empty());
        result
    }
    #[test]
    fn native_ppl_input_pointer_selection_paste_and_confirm_updates_variable() {
        assert_eq!(
            execute(
                "EXPORT TEST() BEGIN LOCAL n:=12; LOCAL ok:=INPUT(n); RETURN {ok,n}; END;",
                vec![
                    DialogEvent::Pointer { x: 112, y: 45 },
                    DialogEvent::Edit(EditCommand::SelectAll),
                    DialogEvent::Text("34".into()),
                    DialogEvent::Pointer { x: 30, y: 227 }
                ]
            ),
            "{1,34}"
        );
    }
    #[test]
    fn native_ppl_matrix_pointer_resize_edit_and_confirm_updates_m1() {
        assert_eq!(
            execute(
                "EXPORT TEST() BEGIN M1:=[[1,2]]; LOCAL result:=EDITMAT(M1); RETURN {M1,result}; END;",
                vec![
                    DialogEvent::Pointer { x: 20, y: 199 },
                    DialogEvent::Pointer { x: 50, y: 55 },
                    DialogEvent::Text("9".into()),
                    DialogEvent::Pointer { x: 30, y: 225 }
                ]
            ),
            "{[[9,0],[1,2]],[[9,0],[1,2]]}"
        );
    }
    #[test]
    fn native_ppl_list_pointer_append_edit_and_confirm_updates_l1() {
        assert_eq!(
            execute(
                "EXPORT TEST() BEGIN L1:={1,2}; LOCAL result:=EDITLIST(L1); RETURN {L1,result}; END;",
                vec![
                    DialogEvent::Pointer { x: 20, y: 202 },
                    DialogEvent::Text("9".into()),
                    DialogEvent::Pointer { x: 30, y: 227 }
                ]
            ),
            "{{1,2,9},{1,2,9}}"
        );
    }
    #[test]
    fn native_ppl_checkbox_and_choice_widgets_write_back_on_confirmation() {
        assert_eq!(
            execute(
                "EXPORT TEST() BEGIN LOCAL a:=0,b:=1; LOCAL ok:=INPUT({{a,1},{b,{\"First\",\"Second\"}}}); RETURN {ok,a,b}; END;",
                vec![
                    DialogEvent::Pointer { x: 120, y: 45 },
                    DialogEvent::Pointer { x: 120, y: 66 },
                    DialogEvent::Pointer { x: 40, y: 75 },
                    DialogEvent::Pointer { x: 80, y: 198 },
                    DialogEvent::Pointer { x: 30, y: 227 }
                ]
            ),
            "{1,1,2}"
        );
    }
    #[test]
    fn input_pointer_cancel_preserves_program_variable() {
        assert_eq!(
            execute(
                "EXPORT TEST() BEGIN LOCAL n:=12; LOCAL ok:=INPUT(n); RETURN {ok,n}; END;",
                vec![
                    DialogEvent::Text("34".into()),
                    DialogEvent::Pointer { x: 140, y: 227 }
                ]
            ),
            "{0,12}"
        );
    }
    #[test]
    fn native_ppl_template_events_evaluate_inside_the_suspended_input_call() {
        assert_eq!(
            execute(
                "EXPORT TEST() BEGIN LOCAL n; INPUT(n); RETURN n; END;",
                vec![
                    DialogEvent::Template(crate::ide::native::expression::TemplateKind::Root),
                    DialogEvent::Text("9".into()),
                    DialogEvent::Edit(EditCommand::Right(false)),
                    DialogEvent::Pointer { x: 30, y: 227 }
                ]
            ),
            "3"
        );
    }
}

impl GuiHost {
    fn request_calculator_view(
        &mut self,
        request: ppl_vm::host::CalculatorView,
        context: Option<ppl_vm::SessionSnapshot>,
    ) -> Result<ppl_vm::host::CalculatorViewOutcome, RuntimeError> {
        self.check_interrupt()?;
        if self.operation_epoch != self.state.operation_epoch.load(Ordering::Acquire) {
            return Err(RuntimeError::kind(ErrorKind::Interrupted));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        lock(&self.state.calculator_views).push_back(CalculatorViewRequest {
            request,
            context,
            await_plot: false,
            reply: tx,
            epoch: self.operation_epoch,
        });
        self.state.notify_redraw();
        loop {
            self.check_interrupt()?;
            if self.operation_epoch != self.state.operation_epoch.load(Ordering::Acquire) {
                return Err(RuntimeError::kind(ErrorKind::Interrupted));
            }
            match rx.recv_timeout(WAIT_SLICE) {
                Ok(Ok(changed)) => return Ok(changed),
                Ok(Err(error)) => return Err(RuntimeError::new(ErrorKind::Unsupported, error)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => {
                    return Err(RuntimeError::new(
                        ErrorKind::Interrupted,
                        "Calculator view request cancelled",
                    ));
                }
            }
        }
    }
}
