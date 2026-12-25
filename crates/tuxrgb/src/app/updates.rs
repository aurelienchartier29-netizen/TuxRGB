//! Updates of TuxRGB.

use super::*;

impl App {
    pub(super) fn on_check_updates(&mut self) -> Task<Message> {
        if self.update.busy() {
            return Task::none();
        }
        self.update = crate::update::State::Checking;
        Task::perform(crate::update::check(), |result| Message::UpdateChecked {
            manual: true,
            result,
        })
    }

    pub(super) fn on_auto_check_updates(&mut self) -> Task<Message> {
        let now = unix_now();
        let recent =
            now.saturating_sub(self.config.updates.last_check) < UPDATE_CHECK_INTERVAL.as_secs();
        if !self.config.updates.auto_check || recent || self.update != crate::update::State::Idle {
            return Task::none();
        }
        self.update = crate::update::State::Checking;
        Task::perform(crate::update::check(), |result| Message::UpdateChecked {
            manual: false,
            result,
        })
    }

    pub(super) fn on_update_checked(
        &mut self,
        manual: bool,
        result: Result<crate::update::Check, String>,
    ) -> Task<Message> {
        use crate::update::{Check, State};
        self.config.updates.last_check = unix_now();
        self.mark_dirty();
        self.update = match result {
            Ok(Check::UpToDate(latest)) => State::UpToDate(latest),
            Ok(Check::Available(release)) => {
                tracing::info!(version = %release.version, "update available");
                if crate::update::dev_auto_update() {
                    self.update = State::Available(release);
                    return self.update(Message::InstallUpdate);
                }
                State::Available(release)
            }
            Err(error) if manual => State::Failed {
                release: None,
                error,
            },
            Err(error) => {
                tracing::info!("automatic update check failed: {error}");
                State::Idle
            }
        };
        self.notify_issues();
        Task::none()
    }

    pub(super) fn on_install_update(&mut self) -> Task<Message> {
        use crate::update::{Method, State};
        let Some(release) = self.update.release().cloned() else {
            return Task::none();
        };
        if matches!(self.update, State::Downloading { .. } | State::Ready { .. }) {
            return Task::none();
        }
        if crate::update::method() == Method::Manual || release.asset.is_none() {
            return self.update(Message::OpenUrl(release.page));
        }
        self.update = State::Downloading {
            release: release.clone(),
            done: 0,
            total: release.asset.as_ref().map_or(0, |a| a.size),
        };
        Task::run(crate::update::download(release), Message::UpdateProgress)
    }

    pub(super) fn on_update_progress(&mut self, p: crate::update::Progress) -> Task<Message> {
        use crate::update::{Progress, Ready, State};
        let Some(release) = self.update.release().cloned() else {
            return Task::none();
        };
        match p {
            Progress::Downloading { done, total } => {
                if matches!(self.update, State::Downloading { .. }) {
                    self.update = State::Downloading {
                        release,
                        done,
                        total,
                    };
                }
                Task::none()
            }
            Progress::Done(Ok(ready)) => {
                let installer = matches!(ready, Ready::Installer(_));
                self.update = State::Ready { release, ready };
                // Windows: the user asked for the update, the
                // installer takes over right away.
                if installer || crate::update::dev_auto_update() {
                    self.update(Message::ApplyUpdate)
                } else {
                    Task::none()
                }
            }
            Progress::Done(Err(error)) => {
                tracing::warn!("update download failed: {error}");
                self.update = State::Failed {
                    release: Some(release),
                    error,
                };
                Task::none()
            }
        }
    }

    pub(super) fn on_apply_update(&mut self) -> Task<Message> {
        let crate::update::State::Ready { ready, .. } = &self.update else {
            return Task::none();
        };
        match ready.clone() {
            #[cfg(unix)]
            crate::update::Ready::AppImage(path) => {
                self.update(Message::UpdateApplied(crate::update::restart(&path, &[])))
            }
            #[cfg(windows)]
            crate::update::Ready::Installer(path) => Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || crate::update::run_installer(&path))
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                },
                Message::UpdateApplied,
            ),
            #[allow(unreachable_patterns)]
            _ => Task::none(),
        }
    }

    pub(super) fn on_update_applied(&mut self, result: Result<(), String>) -> Task<Message> {
        match result {
            // The LEDs keep their colours: the new version takes over.
            Ok(()) => {
                tracing::info!("update applied: TuxRGB restarts");
                self.begin_quit_with(false)
            }
            Err(error) => {
                let release = self.update.release().cloned();
                self.update = crate::update::State::Failed { release, error };
                Task::none()
            }
        }
    }
}
