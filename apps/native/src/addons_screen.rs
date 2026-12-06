//! The Add-ons screen: the reviewed third-party catalog (install pinned after a confirmation, turn on and off, uninstall), the
//! plugins installed and the marketplaces added. Everything goes through `claude plugin` in `cucicode_core::claude_cli`,
//! the way the Tauri app does it.

use std::path::PathBuf;
use std::rc::Rc;

use cucicode_core::claude_cli::{self, CliScope, PluginAction};
use cucicode_core::error::AppResult;
use cucicode_core::toolkit::{self, model::ToolkitScan};
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable, StyledExt, WindowExt};
use gpui_kit::{div, prelude::*, px, AnyElement, Context, Entity, IntoElement, Render, SharedString, Window};

use crate::addons::{addon_state, is_plausible_source, pinned_source, plugin_id, profile_steps, shipped_catalog, short_commit, toggle_steps, Addon, AddonState, Catalog, Step};

const CONTENT_WIDTH: f32 = 860.0;
const INSTALL_TITLE: &str = "This installs code written by someone else";
const MARKETPLACE_TITLE: &str = "Add a marketplace";
const MARKETPLACE_WARNING: &str = "A marketplace lists plugins written by someone else. Adding it installs nothing yet, but you are trusting its source.";
const NO_ADDONS_NOTE: &str = "A few third-party plugins that make Claude cheaper or easier to read. Nothing is installed until you ask, and everything starts off. Only one answer style is on at a time. Switches apply to all your projects by default, so pipeline stages, which load only project settings, are not affected.";

/// Where switches apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchScope {
    AllProjects,
    ThisProject,
}

impl SwitchScope {
    fn cli(self) -> CliScope {
        match self {
            Self::AllProjects => CliScope::User,
            Self::ThisProject => CliScope::Local,
        }
    }
}

/// The Add-ons screen.
pub struct AddonsView {
    project: Option<PathBuf>,
    catalog: Catalog,
    scan: ToolkitScan,
    scope: SwitchScope,
    busy: Option<String>,
    message: Option<(bool, String)>,
    source: Entity<InputState>,
}

impl AddonsView {
    /// An empty screen over the shipped catalog; call [`AddonsView::reload`] to read what is installed.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let source = cx.new(|cx| InputState::new(window, cx).placeholder("owner/repo, a Git URL or a folder"));
        Self { project: None, catalog: shipped_catalog(), scan: ToolkitScan::default(), scope: SwitchScope::AllProjects, busy: None, message: None, source }
    }

    /// The catalog shown.
    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// The installed plugins and added marketplaces, as last read.
    pub fn scan(&self) -> &ToolkitScan {
        &self.scan
    }

    /// The last outcome message and whether it succeeded.
    pub fn message(&self) -> Option<&(bool, String)> {
        self.message.as_ref()
    }

    /// Sets the project that project-scoped switches apply to, and reads what is installed.
    pub fn set_project(&mut self, project: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if self.project != project {
            self.project = project;
            self.scope = SwitchScope::AllProjects;
        }
        self.reload(window, cx);
    }

    /// Reads the installed plugins and marketplaces off the UI thread.
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.project.clone();
        cx.spawn_in(window, async move |this, cx| {
            let scanned = cx.background_spawn(async move { toolkit::scan(project.as_deref()) }).await;
            this.update_in(cx, |view, _, cx| {
                match scanned {
                    Ok(scan) => view.scan = scan,
                    Err(error) => view.message = Some((false, error.to_string())),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Chooses where the on and off switches apply.
    pub fn set_scope(&mut self, scope: SwitchScope, cx: &mut Context<Self>) {
        self.scope = scope;
        cx.notify();
    }

    fn run(&mut self, label: String, done: String, work: impl FnOnce(Option<PathBuf>) -> AppResult<()> + Send + 'static, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(label);
        self.message = None;
        let project = self.project.clone();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx.background_spawn(async move { work(project) }).await;
            this.update_in(cx, |view, window, cx| {
                view.busy = None;
                view.message = Some(match outcome {
                    Ok(()) => (true, done),
                    Err(error) => (false, error.to_string()),
                });
                if let Some((false, error)) = &view.message {
                    log::warn!("add-on change failed: {error}");
                }
                view.reload(window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn apply(steps: Vec<Step>, project: Option<&std::path::Path>) -> AppResult<()> {
        for step in steps {
            claude_cli::plugin(step.action, &step.plugin, step.scope, project)?;
        }
        Ok(())
    }

    /// Installs an add-on pinned to the reviewed commit and leaves it off. Ask first with [`AddonsView::confirm_install`].
    pub fn install(&mut self, addon: &Addon, window: &mut Window, cx: &mut Context<Self>) {
        let (source, id, title) = (pinned_source(addon), plugin_id(addon), addon.title.clone());
        let done = format!("{title} is installed and off. Turn it on when you want it; new sessions pick it up.");
        self.run(
            format!("install {}", addon.id),
            done,
            move |project| {
                claude_cli::marketplace_add(&source, CliScope::User, project.as_deref())?;
                claude_cli::plugin(PluginAction::Install, &id, CliScope::User, project.as_deref())?;
                claude_cli::plugin(PluginAction::Disable, &id, CliScope::User, project.as_deref()).map(|_| ())
            },
            window,
            cx,
        );
    }

    /// Asks before installing code written by someone else: its source, the pinned commit and what runs.
    pub fn confirm_install(&mut self, addon: &Addon, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        let addon = addon.clone();
        let description = SharedString::from(format!(
            "Source: github.com/{} at commit {} (version {}), the one CuciCode was checked against.\nWhat runs: {}\nIt is installed for your user and left off; you turn it on here when you want it.",
            addon.repo,
            short_commit(&addon),
            addon.version,
            addon.hooks
        ));
        let confirm = format!("Install {}", addon.title);
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, addon) = (view.clone(), addon.clone());
            dialog.confirm().title(INSTALL_TITLE).description(description.clone()).ok_text(confirm.clone()).on_ok(move |_, window, cx| {
                view.update(cx, |view, cx| view.install(&addon, window, cx));
                true
            })
        });
    }

    /// Turns an installed add-on on or off in the chosen scope.
    pub fn toggle(&mut self, addon: &Addon, enable: bool, window: &mut Window, cx: &mut Context<Self>) {
        let steps = toggle_steps(&self.catalog, addon, enable, self.scope.cli(), &self.scan.plugins);
        let done = format!("{} turned {}. New sessions pick it up.", addon.title, if enable { "on" } else { "off" });
        self.run(format!("toggle {}", addon.id), done, move |project| Self::apply(steps, project.as_deref()), window, cx);
    }

    /// Applies a profile: its add-ons on, the others off.
    pub fn apply_profile(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.catalog.profiles.get(index).cloned() else {
            return;
        };
        let (steps, missing) = profile_steps(&self.catalog, &profile, self.scope.cli(), &self.scan.plugins);
        let left_out = if missing.is_empty() { String::new() } else { format!(" Not installed, so left out: {}.", missing.iter().map(|addon| addon.title.as_str()).collect::<Vec<_>>().join(", ")) };
        self.run(format!("profile {}", profile.id), format!("{} applied.{left_out}", profile.title), move |project| Self::apply(steps, project.as_deref()), window, cx);
    }

    /// Uninstalls a plugin at user level.
    pub fn uninstall(&mut self, plugin: &str, window: &mut Window, cx: &mut Context<Self>) {
        let plugin = plugin.to_owned();
        let done = format!("{plugin} uninstalled.");
        self.run(format!("uninstall {plugin}"), done, move |project| claude_cli::plugin(PluginAction::Uninstall, &plugin, CliScope::User, project.as_deref()).map(|_| ()), window, cx);
    }

    /// Turns an installed plugin on or off at user level.
    pub fn set_plugin_enabled(&mut self, plugin: &str, enable: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (plugin, action) = (plugin.to_owned(), if enable { PluginAction::Enable } else { PluginAction::Disable });
        let done = format!("{plugin} turned {}.", if enable { "on" } else { "off" });
        self.run(format!("enable {plugin}"), done, move |project| claude_cli::plugin(action, &plugin, CliScope::User, project.as_deref()).map(|_| ()), window, cx);
    }

    /// Adds the marketplace typed in the box, after the person confirmed it.
    pub fn add_marketplace(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        let done = format!("Marketplace {source} added.");
        self.run("marketplace add".to_owned(), done, move |project| claude_cli::marketplace_add(&source, CliScope::User, project.as_deref()).map(|_| ()), window, cx);
    }

    /// Asks before adding the marketplace typed in the box.
    pub fn confirm_marketplace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.source.read(cx).value().trim().to_owned();
        if !is_plausible_source(&source) {
            window.push_notification(Notification::error("Type a marketplace source: owner/repo, a Git URL or a folder."), cx);
            return;
        }
        let view = cx.entity();
        let description = SharedString::from(format!("{MARKETPLACE_WARNING}\nSource: {source}"));
        let source = Rc::new(source);
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, source) = (view.clone(), Rc::clone(&source));
            dialog.confirm().title(MARKETPLACE_TITLE).description(description.clone()).ok_text("Add").on_ok(move |_, window, cx| {
                view.update(cx, |view, cx| view.add_marketplace(source.to_string(), window, cx));
                true
            })
        });
    }

    /// Re-reads a marketplace's plugin list.
    pub fn update_marketplace(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = name.to_owned();
        let done = format!("Marketplace {name} updated.");
        self.run(format!("marketplace update {name}"), done, move |_| claude_cli::marketplace_update(&name).map(|_| ()), window, cx);
    }

    /// Removes a marketplace.
    pub fn remove_marketplace(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = name.to_owned();
        let done = format!("Marketplace {name} removed.");
        self.run(format!("marketplace remove {name}"), done, move |_| claude_cli::marketplace_remove(&name).map(|_| ()), window, cx);
    }

    fn addon_card(&self, index: usize, addon: &Addon, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted, ok) = (theme.border, theme.muted_foreground, theme.success);
        let state = addon_state(addon, &self.scan.plugins);
        let idle = self.busy.is_none();
        let (install_addon, toggle_addon) = (addon.clone(), addon.clone());
        let plugin = plugin_id(addon);
        let buttons = h_flex()
            .gap_2()
            .when(state == AddonState::Missing, |row| {
                row.child(
                    Button::new(("addon-install", index)).small().label("Install…").disabled(!idle).on_click(cx.listener(move |view, _, window, cx| view.confirm_install(&install_addon, window, cx))),
                )
            })
            .when(state != AddonState::Missing, |row| {
                let on = state == AddonState::On;
                row.child(
                    Button::new(("addon-toggle", index))
                        .small()
                        .label(if on { "Turn off" } else { "Turn on" })
                        .disabled(!idle)
                        .on_click(cx.listener(move |view, _, window, cx| view.toggle(&toggle_addon, !on, window, cx))),
                )
                .child(Button::new(("addon-uninstall", index)).small().label("Uninstall").disabled(!idle).on_click(cx.listener(move |view, _, window, cx| view.uninstall(&plugin, window, cx))))
            })
            .children(self.busy.as_ref().filter(|label| label.ends_with(&addon.id)).map(|_| Spinner::new().small()));
        v_flex()
            .id(("addon", index))
            .test_support()
            .gap_1()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .child(div().font_semibold().child(addon.title.clone()))
                    .child(div().text_xs().text_color(muted).child(if addon.is_style { "answer style" } else { "coding" }))
                    .child(div().text_xs().text_color(muted).child(format!("{} · {}", addon.repo, addon.version)))
                    .child(div().flex_1())
                    .child(div().id(("addon-state", index)).text_sm().text_color(if state == AddonState::On { ok } else { muted }).child(state.label())),
            )
            .child(div().text_sm().child(addon.summary.clone()))
            .child(div().text_xs().text_color(muted).child(addon.advice.clone()))
            .child(buttons)
            .into_any_element()
    }

    fn installed_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        let idle = self.busy.is_none();
        let plugins = self.scan.plugins.iter().enumerate().map(|(index, plugin)| {
            let (toggle_id, remove_id, enabled) = (plugin.id.clone(), plugin.id.clone(), plugin.enabled);
            h_flex()
                .id(("plugin", index))
                .test_support()
                .gap_2()
                .items_center()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(border)
                .child(div().flex_1().min_w_0().truncate().text_sm().child(plugin.id.clone()))
                .child(div().text_xs().text_color(muted).child(format!("{} · {}", plugin.scope, plugin.version.clone().unwrap_or_default())))
                .child(
                    Button::new(("plugin-toggle", index))
                        .ghost()
                        .xsmall()
                        .label(if enabled { "Turn off" } else { "Turn on" })
                        .disabled(!idle)
                        .on_click(cx.listener(move |view, _, window, cx| view.set_plugin_enabled(&toggle_id, !enabled, window, cx))),
                )
                .child(
                    Button::new(("plugin-remove", index))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(IconName::Delete))
                        .disabled(!idle)
                        .on_click(cx.listener(move |view, _, window, cx| view.uninstall(&remove_id, window, cx))),
                )
        });
        let marketplaces = self.scan.marketplaces.iter().enumerate().map(|(index, marketplace)| {
            let (update_name, remove_name) = (marketplace.name.clone(), marketplace.name.clone());
            h_flex()
                .id(("marketplace", index))
                .test_support()
                .gap_2()
                .items_center()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(border)
                .child(div().flex_1().min_w_0().truncate().text_sm().child(marketplace.name.clone()))
                .child(div().text_xs().text_color(muted).child(format!("{} plugins", marketplace.plugins.len())))
                .child(
                    Button::new(("marketplace-update", index))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(IconName::Redo))
                        .disabled(!idle)
                        .on_click(cx.listener(move |view, _, window, cx| view.update_marketplace(&update_name, window, cx))),
                )
                .child(
                    Button::new(("marketplace-remove", index))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(IconName::Delete))
                        .disabled(!idle)
                        .on_click(cx.listener(move |view, _, window, cx| view.remove_marketplace(&remove_name, window, cx))),
                )
        });
        v_flex()
            .gap_3()
            .child(div().font_semibold().child("Installed plugins"))
            .child(v_flex().rounded_md().border_1().border_color(border).children(plugins))
            .child(div().font_semibold().child("Marketplaces"))
            .child(v_flex().rounded_md().border_1().border_color(border).children(marketplaces))
            .child(
                h_flex().gap_2().child(div().flex_1().child(Input::new(&self.source).small())).child(
                    Button::new("marketplace-add")
                        .small()
                        .icon(Icon::new(IconName::Plus))
                        .label("Add marketplace…")
                        .disabled(!idle)
                        .on_click(cx.listener(|view, _, window, cx| view.confirm_marketplace(window, cx))),
                ),
            )
            .into_any_element()
    }
}

impl Render for AddonsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, muted, ok, bad) = (theme.background, theme.muted_foreground, theme.success, theme.danger);
        let scope_buttons = [(SwitchScope::AllProjects, "in all my projects"), (SwitchScope::ThisProject, "in this project, for me")]
            .into_iter()
            .filter(|(scope, _)| *scope == SwitchScope::AllProjects || self.project.is_some())
            .map(|(scope, label)| Button::new(label).ghost().xsmall().selected(self.scope == scope).label(label).on_click(cx.listener(move |view, _, _, cx| view.set_scope(scope, cx))))
            .collect::<Vec<_>>();
        let profiles = self.catalog.profiles.iter().enumerate().map(|(index, profile)| {
            let missing = profile_steps(&self.catalog, profile, self.scope.cli(), &self.scan.plugins).1;
            let tip = if missing.is_empty() { profile.summary.clone() } else { format!("Install first: {}", missing.iter().map(|addon| addon.title.as_str()).collect::<Vec<_>>().join(", ")) };
            Button::new(("addon-profile", index))
                .small()
                .label(profile.title.clone())
                .tooltip(tip)
                .disabled(self.busy.is_some())
                .on_click(cx.listener(move |view, _, window, cx| view.apply_profile(index, window, cx)))
        });
        let profiles = profiles.collect::<Vec<_>>();
        let cards: Vec<AnyElement> = self.catalog.addons.iter().enumerate().map(|(index, addon)| self.addon_card(index, addon, cx)).collect();
        let message = self.message.clone().map(|(good, text)| div().id("addons-message").text_sm().text_color(if good { ok } else { bad }).child(text));
        let installed = self.installed_section(cx);
        div().id("addons").size_full().bg(background).overflow_y_scroll().flex().flex_col().items_center().child(
            v_flex()
                .flex_shrink_0()
                .w_full()
                .max_w(px(CONTENT_WIDTH))
                .gap_4()
                .p_6()
                .child(div().text_xl().font_semibold().child("Add-ons"))
                .child(div().text_sm().text_color(muted).child(NO_ADDONS_NOTE))
                .child(h_flex().gap_2().items_center().child(div().text_sm().child("Turn on and off")).children(scope_buttons))
                .children(message)
                .child(h_flex().gap_2().flex_wrap().children(profiles))
                .children(cards)
                .child(installed),
        )
    }
}
