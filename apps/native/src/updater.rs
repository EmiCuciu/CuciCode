//! The update control in the sidebar: it checks for a newer CuciCode Native at startup and on request, shows
//! "Update available vX" with an install button, downloads with progress, verifies the signature and then installs
//! and restarts. The work itself is in `update`; this is the entity that runs it off the UI thread and draws it.

use cucicode_core::error::AppResult;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{v_flex, ActiveTheme, Sizable};
use gpui_kit::{div, prelude::*, px, Context, IntoElement, Render, Window};
use semver::Version;
use tokio::sync::mpsc::unbounded_channel;

use crate::update::config::{public_key, RELEASES_PAGE, SKIP_STARTUP_CHECK_VARIABLE};
use crate::update::install::{run_installer, stage_verified, staging_folder};
use crate::update::manifest::parse_version;
use crate::update::status::{percent, UpdateStatus, FULL_PERCENT};
use crate::update::{client, AvailableUpdate};

const PROGRESS_HEIGHT: f32 = 4.0;
const CHECK_LABEL: &str = "Check for updates";
const INSTALL_LABEL: &str = "Install and restart";
const RELEASES_LABEL: &str = "Download from the releases page";

enum InstallMessage {
    Progress { received: u64, total: Option<u64> },
    Verifying,
    Done(Result<(), String>),
}

/// The running version, the state of the update flow and the actions on it.
pub struct Updater {
    current: Version,
    status: UpdateStatus,
}

impl Default for Updater {
    fn default() -> Self {
        Self::new()
    }
}

impl Updater {
    /// An updater for the version this binary was built as.
    pub fn new() -> Self {
        let current = parse_version(env!("CARGO_PKG_VERSION")).unwrap_or_else(|error| {
            log::error!("this build's version is unreadable: {error}");
            Version::new(0, 0, 0)
        });
        Self { current, status: UpdateStatus::Idle }
    }

    /// The version that is running.
    pub fn current(&self) -> &Version {
        &self.current
    }

    /// Where the flow stands.
    pub fn status(&self) -> &UpdateStatus {
        &self.status
    }

    /// The check that runs when the app starts; it stays silent when nothing is found or the network is down, and it
    /// does not run at all when the environment turns it off.
    pub fn check_at_startup(&mut self, cx: &mut Context<Self>) {
        if std::env::var_os(SKIP_STARTUP_CHECK_VARIABLE).is_some() {
            return;
        }
        self.check(false, cx);
    }

    /// Looks for a newer version; `announce` says whether "up to date" and a failure are shown, as they are when asked for.
    pub fn check(&mut self, announce: bool, cx: &mut Context<Self>) {
        if self.status.is_busy() {
            return;
        }
        self.status = UpdateStatus::Checking;
        cx.notify();
        let current = self.current.clone();
        cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async move { client::check(&current) }).await;
            this.update(cx, |updater, cx| updater.finish_check(found, announce, cx)).ok();
        })
        .detach();
    }

    fn finish_check(&mut self, found: AppResult<Option<AvailableUpdate>>, announce: bool, cx: &mut Context<Self>) {
        self.status = match found {
            Ok(Some(update)) => UpdateStatus::Available(update),
            Ok(None) if announce => UpdateStatus::UpToDate,
            Ok(None) => UpdateStatus::Idle,
            Err(error) => {
                log::warn!("checking for updates failed: {error}");
                if announce {
                    UpdateStatus::Failed(error.to_string())
                } else {
                    UpdateStatus::Idle
                }
            }
        };
        cx.notify();
    }

    /// Downloads the offered update, verifies its signature, runs the installer and quits so it can replace the app.
    pub fn install(&mut self, cx: &mut Context<Self>) {
        let UpdateStatus::Available(update) = self.status.clone() else {
            return;
        };
        self.status = UpdateStatus::Downloading { update: update.clone(), received: 0, total: None };
        cx.notify();
        let (sender, mut receiver) = unbounded_channel();
        let work = update.clone();
        cx.background_spawn(async move {
            let outcome = download_verify_and_run(&work, &sender);
            sender.send(InstallMessage::Done(outcome.map_err(|error| error.to_string()))).ok();
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Some(message) = receiver.recv().await {
                let finished = matches!(message, InstallMessage::Done(_));
                if this.update(cx, |updater, cx| updater.apply(&update, message, cx)).is_err() || finished {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply(&mut self, update: &AvailableUpdate, message: InstallMessage, cx: &mut Context<Self>) {
        match message {
            InstallMessage::Progress { received, total } => self.status = UpdateStatus::Downloading { update: update.clone(), received, total },
            InstallMessage::Verifying => self.status = UpdateStatus::Verifying(update.clone()),
            InstallMessage::Done(Ok(())) => cx.quit(),
            InstallMessage::Done(Err(error)) => {
                log::warn!("installing the update failed: {error}");
                self.status = UpdateStatus::Failed(error);
            }
        }
        cx.notify();
    }
}

fn download_verify_and_run(update: &AvailableUpdate, sender: &tokio::sync::mpsc::UnboundedSender<InstallMessage>) -> AppResult<()> {
    let bytes = client::download(update, &|received, total| {
        sender.send(InstallMessage::Progress { received, total }).ok();
    })?;
    sender.send(InstallMessage::Verifying).ok();
    let path = stage_verified(update, &bytes, &public_key()?, &staging_folder())?;
    run_installer(&path)
}

impl Render for Updater {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        let label = self.status.label();
        let color = if matches!(self.status, UpdateStatus::Failed(_)) { danger } else { muted };
        let action = match &self.status {
            UpdateStatus::Available(_) => Some(Button::new("update-install").primary().small().label(INSTALL_LABEL).on_click(cx.listener(|updater, _, _, cx| updater.install(cx))).into_any_element()),
            UpdateStatus::Downloading { received, total, .. } => {
                let done = percent(*received, *total).unwrap_or(0);
                Some(div().w_full().h(px(PROGRESS_HEIGHT)).child(Progress::new("update-progress").value(f32::from(done).min(f32::from(FULL_PERCENT)))).into_any_element())
            }
            UpdateStatus::Failed(_) => Some(Button::new("update-releases").ghost().small().label(RELEASES_LABEL).on_click(|_, _, cx| cx.open_url(RELEASES_PAGE)).into_any_element()),
            status if status.is_busy() => None,
            _ => Some(Button::new("update-check").ghost().small().label(CHECK_LABEL).on_click(cx.listener(|updater, _, _, cx| updater.check(true, cx))).into_any_element()),
        };
        v_flex()
            .id("updater")
            .gap_1()
            .px_2()
            .py_1()
            .child(div().text_xs().text_color(muted).child(format!("CuciCode Native v{}", self.current)))
            .when(!label.is_empty(), |column| column.child(div().text_xs().text_color(color).child(label)))
            .children(action)
    }
}
