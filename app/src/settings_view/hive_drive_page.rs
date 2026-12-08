use ::settings::ToggleableSetting as _;
use hive_core::ui::appearance::Appearance;
use hive_errors::report_if_error;
use hive_features::FeatureFlag;
use hive_server_auth::auth_state::AuthStateProvider;
use hiveui::elements::{
    Container, Element, Flex, MouseStateHandle, ParentElement, Shrinkable, Text,
};
use hiveui::fonts::Weight;
use hiveui::keymap::ContextPredicate;
use hiveui::ui_components::button::ButtonVariant;
use hiveui::ui_components::components::{Coords, UiComponent, UiComponentStyles};
use hiveui::ui_components::switch::SwitchStateHandle;
use hiveui::{
    Action, AppContext, Entity, SingletonEntity, TypedActionView, View, ViewContext, ViewHandle, id,
};

use super::settings_page::{
    AdditionalInfo, MatchData, PageType, SettingsPageMeta, SettingsPageViewHandle, SettingsWidget,
    render_body_item,
};
use super::{
    LocalOnlyIconState, SettingActionPairContexts, SettingActionPairDescriptions, SettingsAction,
    SettingsSection, ToggleSettingActionPair, ToggleState, flags,
};
use crate::auth::auth_manager::{AuthManager, AuthManagerEvent};
use crate::drive::settings::HiveDriveSettings;

#[derive(Debug, Clone)]
pub enum HiveDriveSettingsPageAction {
    ToggleShowHiveDrive,
    SignUp,
    OpenUrl(String),
}

pub fn init_actions_from_parent_view<T: Action + Clone>(
    app: &mut AppContext,
    context: &ContextPredicate,
    builder: fn(SettingsAction) -> T,
) {
    ToggleSettingActionPair::add_toggle_setting_action_pairs_as_bindings(
        vec![ToggleSettingActionPair::custom(
            SettingActionPairDescriptions::new("Enable Drive", "Disable Drive"),
            builder(SettingsAction::HiveDrive(
                HiveDriveSettingsPageAction::ToggleShowHiveDrive,
            )),
            SettingActionPairContexts::new(
                context.clone() & !id!(flags::ENABLE_HIVE_DRIVE) & !id!("IsAnonymousUser"),
                context.clone() & id!(flags::ENABLE_HIVE_DRIVE) & !id!("IsAnonymousUser"),
            ),
            None,
        )],
        app,
    );
}

pub enum HiveDriveSettingsPageEvent {
    SignUp,
}

pub struct HiveDriveSettingsPageView {
    page: PageType<Self>,
}

impl HiveDriveSettingsPageView {
    pub fn new(ctx: &mut ViewContext<Self>) -> Self {
        ctx.subscribe_to_model(&AuthManager::handle(ctx), |_, _, event, ctx| {
            if matches!(event, AuthManagerEvent::AuthComplete) {
                ctx.notify();
            }
        });
        Self {
            page: PageType::new_uncategorized(
                vec![
                    Box::new(HiveDriveHeaderWidget::default()),
                    Box::new(HiveDriveToggleWidget::default()),
                ],
                None,
            ),
        }
    }
}

impl Entity for HiveDriveSettingsPageView {
    type Event = HiveDriveSettingsPageEvent;
}

impl TypedActionView for HiveDriveSettingsPageView {
    type Action = HiveDriveSettingsPageAction;

    fn handle_action(&mut self, action: &Self::Action, ctx: &mut ViewContext<Self>) {
        match action {
            HiveDriveSettingsPageAction::ToggleShowHiveDrive => {
                HiveDriveSettings::handle(ctx).update(ctx, |settings, ctx| {
                    report_if_error!(settings.enable_hive_drive.toggle_and_save_value(ctx));
                });
                ctx.notify();
            }
            HiveDriveSettingsPageAction::SignUp => {
                ctx.emit(HiveDriveSettingsPageEvent::SignUp);
            }
            HiveDriveSettingsPageAction::OpenUrl(url) => {
                ctx.open_url(url.as_str());
            }
        }
    }
}

impl View for HiveDriveSettingsPageView {
    fn ui_name() -> &'static str {
        "HiveDrivePage"
    }

    fn render(&self, app: &AppContext) -> Box<dyn Element> {
        self.page.render(self, app)
    }
}

impl SettingsPageMeta for HiveDriveSettingsPageView {
    fn section() -> SettingsSection {
        SettingsSection::HiveDrive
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

impl From<ViewHandle<HiveDriveSettingsPageView>> for SettingsPageViewHandle {
    fn from(view_handle: ViewHandle<HiveDriveSettingsPageView>) -> Self {
        SettingsPageViewHandle::HiveDrive(view_handle)
    }
}

#[derive(Default)]
struct HiveDriveHeaderWidget {
    sign_up_button: MouseStateHandle,
}

impl SettingsWidget for HiveDriveHeaderWidget {
    type View = HiveDriveSettingsPageView;

    fn search_terms(&self) -> &str {
        "hive drive sign up"
    }

    fn should_render(&self, app: &AppContext) -> bool {
        FeatureFlag::SkipFirebaseAnonymousUser.is_enabled()
            && AuthStateProvider::as_ref(app)
                .get()
                .is_anonymous_or_logged_out()
    }

    fn render(
        &self,
        _view: &Self::View,
        appearance: &Appearance,
        _app: &AppContext,
    ) -> Box<dyn Element> {
        let ui_builder = appearance.ui_builder();

        let message = Container::new(
            Text::new_inline(
                "To use Drive, please create an account.".to_string(),
                appearance.ui_font_family(),
                14.,
            )
            .with_color(
                appearance
                    .theme()
                    .sub_text_color(appearance.theme().surface_2())
                    .into_solid(),
            )
            .finish(),
        )
        .with_margin_right(16.)
        .finish();

        let button = Container::new(
            ui_builder
                .button(ButtonVariant::Accent, self.sign_up_button.clone())
                .with_style(UiComponentStyles {
                    font_size: Some(14.),
                    font_weight: Some(Weight::Semibold),
                    border_radius: Some(hiveui::elements::CornerRadius::with_all(
                        hiveui::elements::Radius::Pixels(4.),
                    )),
                    padding: Some(Coords {
                        top: 8.,
                        bottom: 8.,
                        left: 24.,
                        right: 24.,
                    }),
                    ..Default::default()
                })
                .with_text_label("Sign up".to_owned())
                .build()
                .on_click(move |ctx, _, _| {
                    ctx.dispatch_typed_action(HiveDriveSettingsPageAction::SignUp);
                })
                .finish(),
        )
        .finish();

        Container::new(
            Flex::row()
                .with_cross_axis_alignment(hiveui::elements::CrossAxisAlignment::Center)
                .with_child(Shrinkable::new(1., message).finish())
                .with_child(button)
                .finish(),
        )
        .with_padding_bottom(15.)
        .finish()
    }
}

#[derive(Default)]
struct HiveDriveToggleWidget {
    switch_state: SwitchStateHandle,
    info_icon_mouse_state: MouseStateHandle,
}

impl SettingsWidget for HiveDriveToggleWidget {
    type View = HiveDriveSettingsPageView;

    fn search_terms(&self) -> &str {
        "hive drive tools panel command palette search workflows prompts notebooks environment variables"
    }

    fn should_render(&self, app: &AppContext) -> bool {
        HiveDriveSettings::is_hive_drive_available(app)
    }

    fn render(
        &self,
        _view: &Self::View,
        appearance: &Appearance,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let settings = HiveDriveSettings::as_ref(app);

        render_body_item::<HiveDriveSettingsPageAction>(
            "Drive".into(),
            Some(AdditionalInfo {
                mouse_state: self.info_icon_mouse_state.clone(),
                on_click_action: Some(HiveDriveSettingsPageAction::OpenUrl(
                    "https://github.com/xhusnain/hive#readme".to_string(),
                )),
                secondary_text: None,
                tooltip_override_text: None,
            }),
            LocalOnlyIconState::Hidden,
            ToggleState::Enabled,
            appearance,
            appearance
                .ui_builder()
                .switch(self.switch_state.clone())
                .check(*settings.enable_hive_drive)
                .build()
                .on_click(|ctx, _, _| {
                    ctx.dispatch_typed_action(HiveDriveSettingsPageAction::ToggleShowHiveDrive);
                })
                .finish(),
            Some("Drive is a workspace in your terminal where you can save Workflows, Notebooks, Prompts, and Environment Variables for personal use or to share with a team.".into()),
        )
    }
}
