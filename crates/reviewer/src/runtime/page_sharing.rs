use std::sync::{Arc, Mutex, PoisonError};

use component_core::EventEnvelope;
use crossbeam_channel::Sender as EventSender;
use review_explore_page_host::{
    NetworkAccess, NetworkListener, PageNetwork, TunnelProgram, TunnelReport,
};

#[derive(Default)]
struct ShareState {
    desired: NetworkAccess,
    applied: Option<NetworkAccess>,
}

pub(super) struct PageSharing {
    network: PageNetwork,
    events: EventSender<EventEnvelope>,
    state: Mutex<ShareState>,
    tunnel: TunnelProgram,
    #[cfg(test)]
    bind_address: Option<std::net::Ipv4Addr>,
}

impl PageSharing {
    pub(super) fn new(
        network: PageNetwork,
        events: EventSender<EventEnvelope>,
        tunnel: TunnelProgram,
    ) -> Self {
        Self {
            network,
            events,
            state: Mutex::new(ShareState::default()),
            tunnel,
            #[cfg(test)]
            bind_address: None,
        }
    }

    #[cfg(test)]
    pub(super) fn at_address(mut self, address: std::net::Ipv4Addr) -> Self {
        self.bind_address = Some(address);
        self
    }

    pub(super) fn open_tunnel(&self) {
        let events = self.events.clone();
        let report: TunnelReport = Arc::new(move |state| {
            let _ = events.send(EventEnvelope::new(ui_events::ExplorePageTunnel(state)));
        });
        self.network.open_tunnel(&self.tunnel, &report);
    }

    pub(super) fn close_tunnel(&self) {
        self.network.close_tunnel();
    }

    pub(super) fn apply(&self, access: &NetworkAccess) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.desired = access.clone();
        self.apply_locked(&mut state);
    }

    pub(super) fn retry(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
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
                let events = self.events.clone();
                self.network.share(listener, move |url| {
                    let shared = ui_events::ExplorePageShared(url.to_owned());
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
            return NetworkListener::bind_at(address, access.first_port);
        }
        NetworkListener::bind(access)
    }

    fn send<E: component_core::ApplicationEvent>(&self, event: E) {
        let _ = self.events.send(EventEnvelope::new(event));
    }
}
