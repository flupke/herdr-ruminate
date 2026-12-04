use comment_editor::{CommentEditor, KeymapSetting};
use review_explore_page_settings::{ExplorePageSetting, ExplorePageSettings};
use review_explore_page_tunnel::TunnelState;
use ui_actions::{Action, ExplorePageAction, SettingsAction};
use ui_events::{ExplorePageSettingsLoaded, ExplorePageTunnel};
use ui_shortcuts::{
    ExploreCommand, ExploreGlobalShortcut, ExplorePageSettingShortcut, ExploreSettingShortcut,
    ExploreShortcut,
};
use ui_theme::Palette;

use super::flow::{Content, ConversationLayout};
use super::input::ExploreKey;
use super::network_page::TunnelView;
use super::{Control, ExploreComponent, SettingControl};

const FIRST_PORT_TITLE: &str = "First port · Enter save · Tab cancel";

#[derive(Default)]
pub(super) struct PageSettings {
    saved: ExplorePageSettings,
    field: Option<FieldEdit>,
    tunnel: TunnelView,
}

struct FieldEdit {
    editor: CommentEditor,
    error: Option<String>,
}

impl PageSettings {
    pub(super) fn tunnel(&self) -> &TunnelView {
        &self.tunnel
    }

    pub(super) fn editing(&self) -> bool {
        self.field.is_some()
    }

    pub(super) fn editor(&self) -> Option<(&CommentEditor, &'static str)> {
        self.field
            .as_ref()
            .map(|field| (&field.editor, FIRST_PORT_TITLE))
    }

    pub(super) fn change(
        &mut self,
        setting: ExplorePageSettingShortcut,
        keymap: &KeymapSetting,
    ) -> Vec<Action> {
        match setting {
            ExplorePageSettingShortcut::Tunnel => self.set_tunnel(!self.tunnel.state().is_on()),
            ExplorePageSettingShortcut::FirstPort => {
                self.field = Some(FieldEdit {
                    editor: CommentEditor::single_line(
                        &self.saved.network.first_port.to_string(),
                        keymap,
                    ),
                    error: None,
                });
                Vec::new()
            }
        }
    }

    pub(super) fn set_tunnel(&mut self, enabled: bool) -> Vec<Action> {
        if enabled == self.tunnel.state().is_on() {
            return Vec::new();
        }
        let (state, action) = if enabled {
            (TunnelState::Opening, ExplorePageAction::OpenTunnel)
        } else {
            (TunnelState::Off, ExplorePageAction::CloseTunnel)
        };
        self.tunnel = TunnelView::new(state);
        vec![Action::ExplorePage(action)]
    }

    fn save_field(&mut self) -> Vec<Action> {
        let Some(edit) = &mut self.field else {
            return Vec::new();
        };
        match ExplorePageSetting::first_port(&edit.editor.text()) {
            Ok(setting) => {
                self.field = None;
                self.save(setting)
            }
            Err(error) => {
                edit.error = Some(error);
                Vec::new()
            }
        }
    }

    fn save(&mut self, setting: ExplorePageSetting) -> Vec<Action> {
        self.saved.set(setting);
        vec![Action::Settings(SettingsAction::SaveExplorePage(setting))]
    }

    fn close_field(&mut self) {
        self.field = None;
    }

    fn key(&mut self, input: ExploreKey) -> Option<Vec<Action>> {
        let edit = self.field.as_mut()?;
        match input.command {
            Some(ExploreCommand::Explore(ExploreShortcut::Confirm)) => {
                return Some(self.save_field());
            }
            Some(ExploreCommand::Global(ExploreGlobalShortcut::CycleFocus)) => self.close_field(),
            _ => edit.editor.input(input.key),
        }
        Some(Vec::new())
    }

    fn paste(&mut self, text: &str) -> bool {
        let Some(edit) = &mut self.field else {
            return false;
        };
        edit.editor.paste(text);
        true
    }

    fn lay_out(&self, layout: &mut ConversationLayout, palette: Palette) {
        let network = &self.saved.network;
        let tunnel_on = self.tunnel.state().is_on();
        layout.gap();
        layout.text("Explore page settings:", palette.dim, None);
        layout.controls([(
            format!("First port: {}", network.first_port),
            Control::Setting(SettingControl::Shortcut(ExploreSettingShortcut::Page(
                ExplorePageSettingShortcut::FirstPort,
            ))),
        )]);
        layout.radio_group(
            "Share over a tunnel:",
            [
                (
                    "Off",
                    !tunnel_on,
                    Control::Setting(SettingControl::Tunnel(false)),
                ),
                (
                    "On",
                    tunnel_on,
                    Control::Setting(SettingControl::Tunnel(true)),
                ),
            ],
        );
        let Some(edit) = &self.field else {
            return;
        };
        layout.push(Content::SettingEditor, 3);
        if let Some(error) = &edit.error {
            layout.text(error.clone(), palette.warning, None);
        }
    }
}

impl ExploreComponent {
    pub(super) fn page_settings_loaded(&mut self, event: &ExplorePageSettingsLoaded) {
        self.page_settings.saved = event.0.clone();
    }

    pub(super) fn tunnel_reported(&mut self, event: &ExplorePageTunnel) {
        self.page_settings.tunnel = TunnelView::new(event.0.clone());
    }

    pub(super) fn leave_page_setting(&mut self) {
        self.page_settings.close_field();
    }

    pub(super) fn page_setting_key(&mut self, input: ExploreKey) -> Option<Vec<Action>> {
        self.page_settings.key(input)
    }

    pub(super) fn paste_page_setting(&mut self, text: &str) -> bool {
        self.page_settings.paste(text)
    }

    pub(super) fn lay_out_page_settings(&self, layout: &mut ConversationLayout, palette: Palette) {
        self.page_settings.lay_out(layout, palette);
    }
}
