//! The Updates settings page: which version this is, what changed in Hive
//! since it was built, and a button that updates it.

use settings::ToggleableSetting as _;
use hive_core::channel::ChannelState;
use hive_core::ui::appearance::Appearance;
use hive_errors::report_if_error;
use hiveui::elements::{
    Container, CrossAxisAlignment, Element, Empty, Flex, MouseStateHandle, ParentElement,
    Shrinkable,
};
use hiveui::ui_components::button::ButtonVariant;
use hiveui::ui_components::components::{UiComponent, UiComponentStyles};
use hiveui::ui_components::switch::SwitchStateHandle;
use hiveui::{AppContext, Entity, SingletonEntity, TypedActionView, View, ViewContext, ViewHandle};

use super::settings_page::{
    LocalOnlyIconState, MatchData, PageTitle, PageType, SettingsPageMeta, SettingsPageViewHandle,
    SettingsWidget, render_body_item,
};
use super::{SettingsSection, ToggleState};
use crate::hive_updates::{
    Change, HiveUpdatesModel, INSTALL_COMMAND, UpdateStatus, installed_commit,
};
use crate::settings::UpdateSettings;
use crate::workspace::WorkspaceAction;

#[derive(Clone, Debug, PartialEq)]
pub enum UpdatesPageAction {
    CheckNow,
    ToggleAutomaticChecks,
    CopyCommand,
}

pub struct UpdatesPageView {
    page: PageType<Self>,
}

impl UpdatesPageView {
    pub fn new(ctx: &mut ViewContext<Self>) -> Self {
        ctx.subscribe_to_model(&HiveUpdatesModel::handle(ctx), |_, _, _, ctx| ctx.notify());
        ctx.subscribe_to_model(&UpdateSettings::handle(ctx), |_, _, _, ctx| ctx.notify());
        let widgets: Vec<Box<dyn SettingsWidget<View = Self>>> = vec![
            Box::new(VersionWidget::default()),
            Box::new(ChangesWidget::default()),
            Box::new(AutomaticChecksWidget::default()),
            Box::new(CommandWidget::default()),
        ];
        Self {
            page: PageType::new_uncategorized(widgets, Some(PageTitle::new("Updates"))),
        }
    }
}

impl Entity for UpdatesPageView {
    type Event = ();
}

impl TypedActionView for UpdatesPageView {
    type Action = UpdatesPageAction;

    fn handle_action(&mut self, action: &Self::Action, ctx: &mut ViewContext<Self>) {
        match action {
            UpdatesPageAction::CheckNow => {
                HiveUpdatesModel::handle(ctx).update(ctx, |model, ctx| model.check_now(ctx));
            }
            UpdatesPageAction::ToggleAutomaticChecks => {
                UpdateSettings::handle(ctx).update(ctx, |settings, ctx| {
                    report_if_error!(settings.check_for_updates.toggle_and_save_value(ctx));
                });
            }
            UpdatesPageAction::CopyCommand => {
                ctx.clipboard()
                    .write(hiveui::clipboard::ClipboardContent::plain_text(
                        INSTALL_COMMAND.to_owned(),
                    ));
            }
        }
        ctx.notify();
    }
}

impl View for UpdatesPageView {
    fn ui_name() -> &'static str {
        "UpdatesSettingsPage"
    }

    fn render(&self, app: &AppContext) -> Box<dyn Element> {
        self.page.render(self, app)
    }
}

impl SettingsPageMeta for UpdatesPageView {
    fn section() -> SettingsSection {
        SettingsSection::Updates
    }

    fn should_render(&self, _ctx: &AppContext) -> bool {
        true
    }

    fn update_filter(&mut self, query: &str, ctx: &mut ViewContext<Self>) -> MatchData {
        self.page.update_filter(query, ctx)
    }

    fn scroll_to_widget(&mut self, widget_id: &'static str) {
        self.page.scroll_to_widget(widget_id)
    }

    fn clear_highlighted_widget(&mut self) {
        self.page.clear_highlighted_widget();
    }
}

impl From<ViewHandle<UpdatesPageView>> for SettingsPageViewHandle {
    fn from(view_handle: ViewHandle<UpdatesPageView>) -> Self {
        SettingsPageViewHandle::Updates(view_handle)
    }
}

fn row(
    appearance: &Appearance,
    label: String,
    description: Option<String>,
    control: Box<dyn Element>,
) -> Box<dyn Element> {
    render_body_item::<UpdatesPageAction>(
        label,
        None,
        LocalOnlyIconState::Hidden,
        ToggleState::Enabled,
        appearance,
        control,
        description,
    )
}

#[derive(Default)]
struct VersionWidget {
    check_button: MouseStateHandle,
}

impl SettingsWidget for VersionWidget {
    type View = UpdatesPageView;

    fn search_terms(&self) -> &str {
        "version update check for updates installed build commit"
    }

    fn render(
        &self,
        _: &UpdatesPageView,
        appearance: &Appearance,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let checking = *HiveUpdatesModel::as_ref(app).status() == UpdateStatus::Checking;
        let mut button = appearance
            .ui_builder()
            .button(ButtonVariant::Secondary, self.check_button.clone())
            .with_text_label(
                if checking {
                    "Checking…"
                } else {
                    "Check for updates"
                }
                .to_owned(),
            );
        if checking {
            button = button.disabled();
        }
        let button = button.build();
        let button = if checking {
            button.finish()
        } else {
            button
                .on_click(|ctx, _, _| ctx.dispatch_typed_action(UpdatesPageAction::CheckNow))
                .finish()
        };
        let version = match (ChannelState::app_version(), installed_commit()) {
            (Some(version), _) => format!("Hive {version}"),
            (None, Some(commit)) => format!("Hive, built from {}", &commit[..7]),
            (None, None) => "Hive (development build)".to_owned(),
        };
        row(
            appearance,
            version,
            Some("Hive updates by rebuilding itself from the latest source on GitHub.".to_owned()),
            button,
        )
    }
}

#[derive(Default)]
struct ChangesWidget {
    update_button: MouseStateHandle,
}

impl ChangesWidget {
    fn render_change(change: &Change, appearance: &Appearance) -> Box<dyn Element> {
        let theme = appearance.theme();
        let builder = appearance.ui_builder();
        let date = builder
            .span(change.date.clone())
            .with_style(UiComponentStyles {
                font_color: Some(theme.nonactive_ui_text_color().into()),
                ..Default::default()
            })
            .build()
            .finish();
        let title = builder
            .span(change.title.clone())
            .with_soft_wrap()
            .with_style(UiComponentStyles {
                font_color: Some(theme.active_ui_text_color().into()),
                ..Default::default()
            })
            .build()
            .finish();
        Container::new(
            Flex::row()
                .with_cross_axis_alignment(CrossAxisAlignment::Start)
                .with_child(
                    hiveui::elements::ConstrainedBox::new(date)
                        .with_width(96.)
                        .finish(),
                )
                .with_child(Shrinkable::new(1., title).finish())
                .finish(),
        )
        .with_padding_top(6.)
        .with_padding_bottom(6.)
        .finish()
    }

    fn render_list(
        &self,
        heading: String,
        changes: &[Change],
        more: usize,
        appearance: &Appearance,
    ) -> Box<dyn Element> {
        let builder = appearance.ui_builder();
        let update_button = builder
            .button(ButtonVariant::Accent, self.update_button.clone())
            .with_text_label("Update now".to_owned())
            .build()
            .on_click(|ctx, _, _| ctx.dispatch_typed_action(WorkspaceAction::RunHiveUpdate))
            .finish();
        let header = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(
                Shrinkable::new(
                    1.,
                    builder
                        .span(heading)
                        .with_style(UiComponentStyles {
                            font_size: Some(appearance.ui_font_size() + 2.),
                            font_weight: Some(hiveui::fonts::Weight::Semibold),
                            ..Default::default()
                        })
                        .build()
                        .finish(),
                )
                .finish(),
            )
            .with_child(update_button)
            .finish();
        let mut list = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(Container::new(header).with_margin_bottom(8.).finish());
        for change in changes {
            list.add_child(Self::render_change(change, appearance));
        }
        if more > 0 {
            list.add_child(
                Container::new(
                    builder
                        .span(format!("…and {more} more"))
                        .with_style(UiComponentStyles {
                            font_color: Some(appearance.theme().nonactive_ui_text_color().into()),
                            ..Default::default()
                        })
                        .build()
                        .finish(),
                )
                .with_padding_top(6.)
                .finish(),
            );
        }
        list.add_child(
            Container::new(
                builder
                    .span(
                        "Update now opens a tab that rebuilds Hive from source (this can take a \
                         while). Quit and reopen Hive when it finishes."
                            .to_owned(),
                    )
                    .with_soft_wrap()
                    .with_style(UiComponentStyles {
                        font_color: Some(appearance.theme().nonactive_ui_text_color().into()),
                        ..Default::default()
                    })
                    .build()
                    .finish(),
            )
            .with_padding_top(12.)
            .finish(),
        );
        Container::new(list.finish())
            .with_padding_top(8.)
            .with_padding_bottom(16.)
            .finish()
    }
}

impl SettingsWidget for ChangesWidget {
    type View = UpdatesPageView;

    fn search_terms(&self) -> &str {
        "what's new changes update now changelog"
    }

    fn render(
        &self,
        _: &UpdatesPageView,
        appearance: &Appearance,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let message = |text: &str| row(appearance, text.to_owned(), None, Empty::new().finish());
        match HiveUpdatesModel::as_ref(app).status() {
            UpdateStatus::NotChecked => message("Check for updates to see what's new."),
            UpdateStatus::Checking => message("Checking GitHub for new changes…"),
            UpdateStatus::UpToDate => message("You're up to date."),
            UpdateStatus::Failed(error) => message(error),
            UpdateStatus::Available { changes, total } => {
                let heading = if *total == 1 {
                    "1 new change".to_owned()
                } else {
                    format!("{total} new changes")
                };
                self.render_list(heading, changes, total - changes.len(), appearance)
            }
            UpdateStatus::Unknown { recent } => {
                self.render_list("Latest changes on GitHub".to_owned(), recent, 0, appearance)
            }
        }
    }
}

#[derive(Default)]
struct AutomaticChecksWidget {
    switch: SwitchStateHandle,
}

impl SettingsWidget for AutomaticChecksWidget {
    type View = UpdatesPageView;

    fn search_terms(&self) -> &str {
        "check for updates automatically daily banner"
    }

    fn render(
        &self,
        _: &UpdatesPageView,
        appearance: &Appearance,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let checked = *UpdateSettings::as_ref(app).check_for_updates;
        let switch = appearance
            .ui_builder()
            .switch(self.switch.clone())
            .check(checked)
            .build()
            .on_click(|ctx, _, _| {
                ctx.dispatch_typed_action(UpdatesPageAction::ToggleAutomaticChecks)
            })
            .finish();
        row(
            appearance,
            "Check for updates automatically".to_owned(),
            Some(
                "Once a day Hive asks GitHub for new changes and shows a banner when there are \
                 some. Nothing is installed until you choose Update."
                    .to_owned(),
            ),
            switch,
        )
    }
}

#[derive(Default)]
struct CommandWidget {
    copy_button: MouseStateHandle,
}

impl SettingsWidget for CommandWidget {
    type View = UpdatesPageView;

    fn search_terms(&self) -> &str {
        "update from terminal install command curl"
    }

    fn render(
        &self,
        _: &UpdatesPageView,
        appearance: &Appearance,
        _: &AppContext,
    ) -> Box<dyn Element> {
        let copy = appearance
            .ui_builder()
            .button(ButtonVariant::Secondary, self.copy_button.clone())
            .with_text_label("Copy command".to_owned())
            .build()
            .on_click(|ctx, _, _| ctx.dispatch_typed_action(UpdatesPageAction::CopyCommand))
            .finish();
        row(
            appearance,
            "Update from any terminal".to_owned(),
            Some(INSTALL_COMMAND.to_owned()),
            copy,
        )
    }
}
