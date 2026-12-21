//! Which engine the calculator starts on, and the fall-back to Native PPL.
//!
//! The saved choice is [`EngineChoice`]. `Automatic` and `Firmware` start the
//! G1 firmware when its files pass the preflight; when they do not, or the
//! session fails or takes too long before it is ready, the calculator shows
//! Native PPL and says why. The reason is shown outside the LCD: nothing here
//! draws on the calculator's screen.
use super::*;
use crate::ide::{EngineChoice, FirmwareSession};
use std::time::{Duration, Instant};

/// How long the firmware may take to become ready before Native takes over.
/// A boot takes about a second; a session that needs this long is stuck.
pub(super) const ENGINE_BOOT_LIMIT: Duration = Duration::from_secs(30);

/// What the file checks say about starting the firmware.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EnginePreflight {
    Pass,
    /// No firmware is configured anywhere: nothing went wrong.
    NotConfigured,
    /// A configured firmware cannot be used; the failed check, in words.
    Failed(String),
}

impl IdeDesktopApp {
    /// The preflight for the firmware as configured in the settings, the
    /// environment and `firmware.toml`. Reads files; starts nothing.
    pub(crate) fn engine_preflight(&self) -> EnginePreflight {
        let report = self.state.firmware.preflight();
        if report.passed() {
            return EnginePreflight::Pass;
        }
        let configured = report.resolved_paths.as_ref().is_some_and(|paths| {
            paths.firmware.is_some()
                || paths.factory_a.is_some()
                || paths.os_rom.is_some()
                || paths.init_data.is_some()
        });
        let failed = report
            .checks
            .iter()
            .find(|check| check.status == ppl_engine::preflight::CheckStatus::Failed);
        match failed {
            // A broken configuration file is a failure, not an absence.
            Some(check) if configured || check.component == "configuration" => {
                EnginePreflight::Failed(format!("{}: {}", check.component, check.message))
            }
            _ => EnginePreflight::NotConfigured,
        }
    }

    /// Applies an engine choice with the given preflight verdict.
    pub(crate) fn start_engine(
        &mut self,
        choice: EngineChoice,
        preflight: EnginePreflight,
        ctx: &egui::Context,
    ) {
        self.state.engine_notice = None;
        self.engine_boot_started = None;
        self.state.native_run_over_firmware = false;
        if choice == EngineChoice::Native {
            self.show_native(ctx);
            return;
        }
        match preflight {
            EnginePreflight::Pass => {
                self.engine_boot_started = Some(Instant::now());
                self.handle_action(IdeAction::SelectBackend(true), ctx);
            }
            EnginePreflight::NotConfigured if choice == EngineChoice::Automatic => {
                self.show_native(ctx);
                self.state.status_message =
                    "G1 Firmware is not configured; using Native PPL".into();
            }
            EnginePreflight::NotConfigured => {
                self.fall_back_to_native("no firmware is configured", ctx);
            }
            EnginePreflight::Failed(reason) => self.fall_back_to_native(&reason, ctx),
        }
    }

    fn show_native(&mut self, ctx: &egui::Context) {
        if self.state.firmware_backend {
            self.handle_action(IdeAction::SelectBackend(false), ctx);
        }
        self.state.queue_action(IdeAction::NativeHome);
    }

    /// Shows Native PPL because the firmware cannot be used, and says why.
    pub(crate) fn fall_back_to_native(&mut self, reason: &str, ctx: &egui::Context) {
        // A session that never became ready is not left running behind Native.
        if self.engine_boot_started.take().is_some() && self.firmware.is_some() {
            self.shut_down_firmware();
        }
        self.show_native(ctx);
        let notice = format!("G1 Firmware is not available ({reason}). Using Native PPL.");
        tracing::warn!(%reason, "G1 Firmware is not available; using Native PPL");
        self.state.status_message = notice.clone();
        self.state.engine_notice = Some(notice);
    }

    /// Ends the wait for an automatically started firmware: ready, failed or
    /// too slow. Called every frame.
    pub(crate) fn watch_engine_boot(&mut self, ctx: &egui::Context) {
        let Some(started) = self.engine_boot_started else {
            return;
        };
        if !self.state.firmware_backend {
            // The user picked another engine meanwhile.
            self.engine_boot_started = None;
            return;
        }
        match self.state.firmware_session.clone() {
            FirmwareSession::Ready | FirmwareSession::Running | FirmwareSession::Stopping => {
                self.engine_boot_started = None;
            }
            FirmwareSession::Unavailable(reason) | FirmwareSession::Failed(reason) => {
                self.fall_back_to_native(&reason, ctx);
            }
            FirmwareSession::Booting | FirmwareSession::Off | FirmwareSession::Sleeping => {
                if started.elapsed() >= ENGINE_BOOT_LIMIT {
                    self.fall_back_to_native(
                        &format!(
                            "it was not ready within {} seconds",
                            ENGINE_BOOT_LIMIT.as_secs()
                        ),
                        ctx,
                    );
                } else {
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
            }
        }
    }

    /// Run, Check and Debug go to the firmware instead of Native PPL.
    pub(crate) fn runs_on_firmware(&self) -> bool {
        self.run_target_override
            .unwrap_or(self.state.run_on_firmware)
    }

    /// Stop belongs to the firmware calculator: it is showing, and no Native
    /// program is running or being compiled.
    pub(crate) fn stops_firmware_program(&self) -> bool {
        self.state.firmware_backend && !self.controller.running() && self.native_compile.is_none()
    }

    /// A firmware run is watched on the firmware calculator.
    pub(crate) fn show_firmware_for_run(&mut self, ctx: &egui::Context) {
        if !self.state.firmware_backend {
            self.state.native_run_over_firmware = false;
            self.handle_action(IdeAction::SelectBackend(true), ctx);
        }
    }

    /// A Native run needs the screen while the firmware calculator has it:
    /// show Native for the run, and remember to give the screen back.
    pub(crate) fn borrow_screen_for_native_run(&mut self, ctx: &egui::Context) {
        if self.state.firmware_backend {
            self.handle_action(IdeAction::SelectBackend(false), ctx);
            self.state.native_run_over_firmware = true;
        }
    }

    /// Gives the screen back to the firmware calculator after a Native run.
    pub(crate) fn return_to_firmware(&mut self, ctx: &egui::Context) {
        if !self.state.native_run_over_firmware {
            return;
        }
        if self.controller.running() || self.native_compile.is_some() {
            self.state.status_message =
                "Stop the program before returning to the calculator".into();
            return;
        }
        self.state.native_run_over_firmware = false;
        self.handle_action(IdeAction::SelectBackend(true), ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ide::PersistentPanelState;
    use crate::ide::firmware::FirmwareClient;

    fn app() -> IdeDesktopApp {
        let mut app = IdeDesktopApp::default();
        // Never start the developer's configured firmware from a unit test.
        app.state.firmware.firmware = "/nonexistent/ppl-test/armfir.elf".into();
        app
    }

    #[test]
    fn files_from_before_the_choice_existed_map_to_firmware_or_automatic() {
        for (saved, choice) in [
            (true, EngineChoice::Firmware),
            (false, EngineChoice::Automatic),
        ] {
            let legacy = serde_json::json!({ "firmware_backend": saved });
            let prefs: PersistentPanelState = serde_json::from_value(legacy).unwrap();
            assert_eq!(prefs.engine, None);
            let mut app = app();
            app.state.apply_persistent(&prefs);
            assert_eq!(app.state.engine_choice, choice);
            assert_eq!(app.state.firmware_backend, saved);
            assert!(
                app.firmware.is_none(),
                "restoring preferences starts nothing"
            );
        }
    }

    #[test]
    fn an_explicit_choice_survives_a_save_and_wins_over_the_old_flag() {
        for choice in EngineChoice::ALL {
            let mut app = app();
            app.state.engine_choice = choice;
            let mut saved = app.state.to_persistent();
            assert_eq!(saved.engine, Some(choice));
            assert_eq!(saved.firmware_backend, choice == EngineChoice::Firmware);
            // The old flag disagreeing changes nothing once a choice is saved.
            saved.firmware_backend = !saved.firmware_backend;
            let json = serde_json::to_string(&saved).unwrap();
            let mut restored = IdeDesktopApp::default();
            restored
                .state
                .apply_persistent(&serde_json::from_str(&json).unwrap());
            assert_eq!(restored.state.engine_choice, choice);
        }
    }

    #[test]
    fn native_never_starts_the_firmware_whatever_the_preflight_says() {
        let ctx = egui::Context::default();
        let mut app = app();
        app.start_engine(EngineChoice::Native, EnginePreflight::Pass, &ctx);
        assert!(!app.state.firmware_backend);
        assert!(app.firmware.is_none());
        assert!(app.engine_boot_started.is_none());
        assert_eq!(app.state.engine_notice, None);
    }

    #[test]
    fn a_passing_preflight_selects_the_firmware_and_arms_the_boot_watch() {
        let ctx = egui::Context::default();
        for choice in [EngineChoice::Automatic, EngineChoice::Firmware] {
            let mut app = app();
            app.start_engine(choice, EnginePreflight::Pass, &ctx);
            assert!(app.state.firmware_backend);
            assert!(app.firmware.is_some(), "the session was started");
            assert!(app.engine_boot_started.is_some());
            assert_eq!(app.state.engine_notice, None);
            // The saved choice is the caller's business, not this function's.
            assert_eq!(app.state.engine_choice, EngineChoice::Automatic);
        }
    }

    #[test]
    fn a_failed_preflight_falls_back_to_native_and_names_the_check() {
        let ctx = egui::Context::default();
        for choice in [EngineChoice::Automatic, EngineChoice::Firmware] {
            let mut app = app();
            app.start_engine(
                choice,
                EnginePreflight::Failed("firmware: file not found".into()),
                &ctx,
            );
            assert!(!app.state.firmware_backend);
            assert!(app.firmware.is_none(), "nothing was started");
            let notice = app.state.engine_notice.clone().unwrap();
            assert!(notice.contains("firmware: file not found"), "{notice}");
            assert!(notice.contains("Native PPL"), "{notice}");
        }
    }

    #[test]
    fn automatic_without_any_firmware_is_native_without_a_warning() {
        let ctx = egui::Context::default();
        let mut app = app();
        app.start_engine(
            EngineChoice::Automatic,
            EnginePreflight::NotConfigured,
            &ctx,
        );
        assert!(!app.state.firmware_backend);
        assert_eq!(app.state.engine_notice, None);
        assert!(app.state.status_message.contains("not configured"));
        // Asking for the firmware explicitly is told that it is missing.
        let mut app = self::app();
        app.start_engine(EngineChoice::Firmware, EnginePreflight::NotConfigured, &ctx);
        assert!(!app.state.firmware_backend);
        assert!(app.state.engine_notice.is_some());
    }

    #[test]
    fn a_session_that_fails_before_ready_falls_back_with_its_reason() {
        let ctx = egui::Context::default();
        for state in [
            FirmwareSession::Unavailable("profile is locked".into()),
            FirmwareSession::Failed("helper exited".into()),
        ] {
            let mut app = app();
            app.state.firmware_backend = true;
            app.engine_boot_started = Some(Instant::now());
            app.state.firmware_session = state.clone();
            app.watch_engine_boot(&ctx);
            assert!(!app.state.firmware_backend, "{state:?}");
            assert!(app.engine_boot_started.is_none());
            let notice = app.state.engine_notice.clone().unwrap();
            assert!(
                notice.contains("profile is locked") || notice.contains("helper exited"),
                "{notice}"
            );
        }
    }

    #[test]
    fn a_boot_past_the_limit_falls_back_and_a_ready_session_ends_the_watch() {
        let ctx = egui::Context::default();
        let mut app = app();
        let (client, _events, _commands) = FirmwareClient::for_test(None);
        app.firmware = Some(client);
        app.state.firmware_backend = true;
        app.state.firmware_session = FirmwareSession::Booting;
        // Within the limit the watch only waits.
        app.engine_boot_started = Some(Instant::now());
        app.watch_engine_boot(&ctx);
        assert!(app.state.firmware_backend);
        assert!(app.engine_boot_started.is_some());
        // Ready ends the watch for good: a later failure is not a fall-back.
        app.state.firmware_session = FirmwareSession::Ready;
        app.watch_engine_boot(&ctx);
        assert!(app.engine_boot_started.is_none());
        app.state.firmware_session = FirmwareSession::Failed("later".into());
        app.watch_engine_boot(&ctx);
        assert!(app.state.firmware_backend);
        assert_eq!(app.state.engine_notice, None);
        // Past the limit while still booting: Native, with the reason.
        app.state.firmware_session = FirmwareSession::Booting;
        let Some(long_ago) = Instant::now().checked_sub(ENGINE_BOOT_LIMIT) else {
            return; // The host's clock started less than the limit ago.
        };
        app.engine_boot_started = Some(long_ago);
        app.watch_engine_boot(&ctx);
        assert!(!app.state.firmware_backend);
        assert!(
            app.state
                .engine_notice
                .as_deref()
                .is_some_and(|notice| notice.contains("not ready within 30 seconds"))
        );
    }

    #[test]
    fn choosing_another_engine_during_the_boot_cancels_the_watch() {
        let ctx = egui::Context::default();
        let mut app = app();
        app.engine_boot_started = Some(Instant::now());
        app.state.firmware_backend = false;
        app.state.firmware_session = FirmwareSession::Failed("unrelated".into());
        app.watch_engine_boot(&ctx);
        assert!(app.engine_boot_started.is_none());
        assert_eq!(app.state.engine_notice, None);
    }

    #[test]
    fn a_native_run_borrows_the_screen_and_gives_it_back() {
        let ctx = egui::Context::default();
        let mut app = app();
        let (client, _events, _commands) = FirmwareClient::for_test(None);
        app.firmware = Some(client);
        app.state.firmware_backend = true;
        app.borrow_screen_for_native_run(&ctx);
        assert!(!app.state.firmware_backend);
        assert!(app.state.native_run_over_firmware);
        assert!(app.firmware.is_some(), "the firmware session keeps running");
        app.return_to_firmware(&ctx);
        assert!(app.state.firmware_backend);
        assert!(!app.state.native_run_over_firmware);
        // With Native already showing there is nothing to borrow or return.
        let mut app = self::app();
        app.borrow_screen_for_native_run(&ctx);
        assert!(!app.state.native_run_over_firmware);
        app.return_to_firmware(&ctx);
        assert!(!app.state.firmware_backend);
    }
}
