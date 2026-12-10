use std::sync::{Mutex, PoisonError};

use component_core::EventEnvelope;
use crossbeam_channel::Sender as EventSender;
use review_explore_page_host::{NetworkAccess, NetworkListener, PageNetwork};

#[derive(Default)]
struct ShareState {
    desired: NetworkAccess,
    applied: Option<NetworkAccess>,
}

pub(super) struct PageSharing {
    network: PageNetwork,
    events: EventSender<EventEnvelope>,
    state: Mutex<ShareState>,
    #[cfg(test)]
    bind_address: Option<std::net::Ipv4Addr>,
}

impl PageSharing {
    pub(super) fn new(network: PageNetwork, events: EventSender<EventEnvelope>) -> Self {
        Self {
            network,
            events,
            state: Mutex::new(ShareState::default()),
            #[cfg(test)]
            bind_address: None,
        }
    }

    #[cfg(test)]
    pub(super) fn at_address(mut self, address: std::net::Ipv4Addr) -> Self {
        self.bind_address = Some(address);
        self
    }

    pub(super) fn apply(&self, access: &NetworkAccess) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.desired = access.clone();
        self.apply_locked(&mut state);
    }

    pub(super) fn retry(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.network.is_secure() {
            self.network.keep_token_for_next_share();
            state.applied = None;
        }
        self.apply_locked(&mut state);
    }

    fn apply_locked(&self, state: &mut ShareState) {
        if state.applied.as_ref() == Some(&state.desired) {
            return;
        }
        self.network.unshare();
        state.applied = None;
        match self.bind(&state.desired) {
            Ok(listener) => {
                if listener.fetches_certificate() {
                    self.send(ui_events::ExplorePageAwaitingCertificate);
                }
                let events = self.events.clone();
                self.network.share(listener, move |page| {
                    let shared = ui_events::ExplorePageShared {
                        url: page.url.to_owned(),
                        plain_http: page.plain_http.map(str::to_owned),
                    };
                    let _ = events.send(EventEnvelope::new(shared));
                });
                state.applied = Some(state.desired.clone());
            }
            Err(error) => self.send(ui_events::ExplorePageNotShared(error.to_string())),
        }
    }

    #[cfg_attr(not(test), allow(clippy::unused_self))]
    fn bind(&self, access: &NetworkAccess) -> std::io::Result<NetworkListener> {
        #[cfg(test)]
        if let Some(address) = self.bind_address {
            return NetworkListener::bind_at(
                address,
                access.first_port,
                self.network.preferred_port(),
            );
        }
        NetworkListener::bind(access, self.network.preferred_port())
    }

    fn send<E: component_core::ApplicationEvent>(&self, event: E) {
        let _ = self.events.send(EventEnvelope::new(event));
    }
}
