use toasts::ToastKind;
use ui_actions::{Action, ExplorePageAction, TerminalAction};
use ui_events::ToastRequested;
use ui_qr_code::QrCode;
use ui_theme::Palette;

use super::{Control, ExploreComponent, flow::ConversationLayout};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SharedLink {
    Unopened,
    Network,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum NetworkControl {
    CopyLink(SharedLink),
    Retry,
}

pub(super) struct PageLink {
    url: String,
    code: Option<QrCode>,
}

impl PageLink {
    fn new(url: String) -> Self {
        Self {
            code: QrCode::new(&url),
            url,
        }
    }

    fn lay_out(&self, layout: &mut ConversationLayout, palette: Palette, link: SharedLink) {
        let control = Control::Network(NetworkControl::CopyLink(link));
        layout.link(self.url.clone(), palette.text, control);
        if let Some(code) = self
            .code
            .as_ref()
            .filter(|code| code.width() <= layout.area.width)
        {
            layout.picture(code.text(), code.height(), Some(control));
        }
    }
}

pub(super) enum NetworkPage {
    AwaitingCertificate,
    Shared {
        link: PageLink,
        plain_http: Option<String>,
    },
    NotShared(String),
}

impl ExploreComponent {
    pub(super) fn page_shared(&mut self, event: &ui_events::ExplorePageShared) {
        self.network_page = Some(NetworkPage::Shared {
            link: PageLink::new(event.url.clone()),
            plain_http: event.plain_http.clone(),
        });
    }

    pub(super) fn page_awaiting_certificate(
        &mut self,
        _: &ui_events::ExplorePageAwaitingCertificate,
    ) {
        self.network_page = Some(NetworkPage::AwaitingCertificate);
    }

    pub(super) fn page_not_shared(&mut self, event: &ui_events::ExplorePageNotShared) {
        self.network_page = Some(NetworkPage::NotShared(event.0.clone()));
    }

    pub(super) fn lay_out_network_page(&self, layout: &mut ConversationLayout, palette: Palette) {
        let Some(page) = &self.network_page else {
            return;
        };
        layout.gap();
        let (link, plain_http) = match page {
            NetworkPage::Shared { link, plain_http } => (link, plain_http),
            NetworkPage::AwaitingCertificate => {
                layout.text(
                    "Getting the Explore page's HTTPS certificate from Tailscale…",
                    palette.dim,
                    None,
                );
                return;
            }
            NetworkPage::NotShared(reason) => {
                layout.text(
                    format!("The Explore page is not served on Tailscale: {reason}"),
                    palette.dim,
                    None,
                );
                layout.controls([("Retry".into(), Control::Network(NetworkControl::Retry))]);
                return;
            }
        };
        let invitation = if self.exploration.is_some() {
            "Open this round from any computer or phone on Tailscale:"
        } else {
            "Open the Explore page from any computer or phone on Tailscale:"
        };
        layout.text(invitation, palette.dim, None);
        link.lay_out(layout, palette, SharedLink::Network);
        if let Some(reason) = plain_http {
            layout.text(
                format!(
                    "The page is on plain HTTP, so it cannot show desktop notifications: {reason}"
                ),
                palette.dim,
                None,
            );
            layout.controls([("Retry".into(), Control::Network(NetworkControl::Retry))]);
        }
    }

    pub(super) fn network_control(&self, control: NetworkControl) -> Vec<Action> {
        match control {
            NetworkControl::CopyLink(link) => self.copy_link(link),
            NetworkControl::Retry => vec![Action::ExplorePage(ExplorePageAction::RetryShare)],
        }
    }

    fn copy_link(&self, link: SharedLink) -> Vec<Action> {
        let url = match link {
            SharedLink::Unopened => match self
                .unopened_page
                .as_ref()
                .and_then(|page| page.url.as_ref())
            {
                Some(url) => url,
                None => return Vec::new(),
            },
            SharedLink::Network => match &self.network_page {
                Some(NetworkPage::Shared { link, .. }) => &link.url,
                _ => return Vec::new(),
            },
        };
        self.events.publish(ToastRequested {
            text: "Copied the page's address to the clipboard".into(),
            kind: ToastKind::Info,
        });
        vec![Action::Terminal(TerminalAction::CopyToClipboard(
            url.clone(),
        ))]
    }
}
