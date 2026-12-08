//! The Profile page of Settings.
//!
//! Hive has no accounts, so this page only shows who Hive thinks you are (the
//! name of your operating-system account) and which version you are running.

use std::sync::Arc;

use hive_core::channel::ChannelState;
use hive_core::ui::appearance::Appearance;
use hive_server_auth::auth_state::{AuthState, AuthStateProvider};
use hiveui::elements::{Border, Container, Element, Empty, Flex, MouseStateHandle, ParentElement};
use hiveui::fonts::Weight;
use hiveui::ui_components::components::{UiComponent, UiComponentStyles};
use hiveui::{AppContext, Entity, SingletonEntity, TypedActionView, View, ViewContext, ViewHandle};

use super::SettingsSection;
use super::settings_page::{
    MatchData, PageTitle, PageType, SettingsPageMeta, SettingsPageViewHandle, SettingsWidget,
};
use crate::workspace::WorkspaceAction;

const VERTICAL_MARGIN: f32 = 24.;

pub struct MainSettingsPageView {
    page: PageType<Self>,
    auth_state: Arc<AuthState>,
}

impl Entity for MainSettingsPageView {
    type Event = ();
}

impl TypedActionView for MainSettingsPageView {
    type Action = ();
}

impl View for MainSettingsPageView {
    fn ui_name() -> &'static str {
        "MainSettingsPage"
    }

    fn render(&self, app: &AppContext) -> Box<dyn Element> {
        self.page.render(self, app)
    }
}

impl MainSettingsPageView {
    pub fn new(ctx: &mut ViewContext<MainSettingsPageView>) -> Self {
        let auth_state = AuthStateProvider::as_ref(ctx).get().clone();

        let mut widgets: Vec<Box<dyn SettingsWidget<View = Self>>> =
            vec![Box::new(ProfileWidget), Box::new(DividerWidget)];
        if ChannelState::app_version().is_some() {
            widgets.push(Box::new(VersionWidget::default()));
        }

        MainSettingsPageView {
            page: PageType::new_uncategorized(widgets, Some(PageTitle::new("Profile"))),
            auth_state,
        }
    }
}

/// Shows who Hive thinks you are. The name comes from the operating-system
/// user account and never leaves this machine.
struct ProfileWidget;

impl SettingsWidget for ProfileWidget {
    type View = MainSettingsPageView;

    fn search_terms(&self) -> &str {
        "profile name user account"
    }

    fn render(
        &self,
        view: &Self::View,
        appearance: &Appearance,
        _app: &AppContext,
    ) -> Box<dyn Element> {
        let name = view
            .auth_state
            .display_name()
            .unwrap_or_else(hive_server_auth::local_user::system_display_name);
        let ui_builder = appearance.ui_builder();
        Flex::column()
            .with_child(
                ui_builder
                    .span(name)
                    .with_style(UiComponentStyles {
                        font_size: Some(16.),
                        font_weight: Some(Weight::Semibold),
                        ..Default::default()
                    })
                    .build()
                    .finish(),
            )
            .with_child(
                Container::new(
                    ui_builder
                        .span(
                            "Your name comes from your computer's user account. \
                             Hive has no accounts and no sign-in."
                                .to_string(),
                        )
                        .with_soft_wrap()
                        .build()
                        .finish(),
                )
                .with_margin_top(4.)
                .finish(),
            )
            .finish()
    }
}

/// The running version, with a button to copy it.
#[derive(Default)]
struct VersionWidget {
    copy_button_mouse_state: MouseStateHandle,
}

impl SettingsWidget for VersionWidget {
    type View = MainSettingsPageView;

    fn search_terms(&self) -> &str {
        "version"
    }

    fn render(
        &self,
        _view: &Self::View,
        appearance: &Appearance,
        _app: &AppContext,
    ) -> Box<dyn Element> {
        let Some(version) = ChannelState::app_version() else {
            return Empty::new().finish();
        };
        let ui_builder = appearance.ui_builder();
        let copy_button = ui_builder
            .copy_button(16., self.copy_button_mouse_state.clone())
            .build()
            .on_click(move |ctx, _, _| {
                ctx.dispatch_typed_action(WorkspaceAction::CopyVersion(version));
            })
            .finish();
        Container::new(
            Flex::row()
                .with_child(
                    ui_builder
                        .span(format!("Version {version}"))
                        .build()
                        .finish(),
                )
                .with_child(Container::new(copy_button).with_padding_left(6.).finish())
                .finish(),
        )
        .with_margin_top(VERTICAL_MARGIN)
        .finish()
    }
}

struct DividerWidget;

impl SettingsWidget for DividerWidget {
    type View = MainSettingsPageView;

    fn search_terms(&self) -> &str {
        ""
    }

    fn render(
        &self,
        _view: &Self::View,
        appearance: &Appearance,
        _app: &AppContext,
    ) -> Box<dyn Element> {
        Container::new(
            Container::new(Empty::new().finish())
                .with_border(Border::bottom(1.).with_border_fill(appearance.theme().outline()))
                .finish(),
        )
        .with_margin_top(VERTICAL_MARGIN)
        .finish()
    }
}

impl SettingsPageMeta for MainSettingsPageView {
    fn section() -> SettingsSection {
        SettingsSection::Account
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

impl From<ViewHandle<MainSettingsPageView>> for SettingsPageViewHandle {
    fn from(view_handle: ViewHandle<MainSettingsPageView>) -> Self {
        SettingsPageViewHandle::Main(view_handle)
    }
}
