//! The plugin as the responder's device: its profiles, its reports, its
//! programs and its controllers, which the responder reads and changes for
//! an initiator.

use hapto_ci::{Controllers, Device, Muid, Offer, ProfileChange, Programs, ReportRequest};

use crate::controllers::limit_claimed;

use super::{CiQueues, Queued, To};
use crate::{Plugin, SavedState};

/// A plugin as the responder's device, with the queue that its reports wait
/// in.
pub(super) struct PluginDevice<'p, P> {
    pub(super) plugin: &'p mut P,
    pub(super) queues: &'p CiQueues,
    /// Where the replies to the message that the responder reads go.
    pub(super) to: To,
    /// The reports that wait for a block.
    pub(super) queued: &'p mut Vec<Queued>,
    /// The instance's saved state, whose marks say which preset is current.
    pub(super) saved: &'p SavedState,
    /// The controllers that the plugin declares, which the engine built when
    /// it made the plugin.
    pub(super) declared: &'p Controllers,
    /// The offers as the plugin listed them at the last tick, which say
    /// where a controller that a profile claims applies.
    pub(super) offers: &'p [Offer],
}

impl<P: Plugin> Device for PluginDevice<'_, P> {
    fn offers(&self, offers: &mut Vec<Offer>) {
        self.plugin.profiles(offers);
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        self.plugin.set_profile(change);
    }

    fn details(&self, offer: &Offer, target: u8, reply: &mut Vec<u8>) -> bool {
        self.plugin.profile_details(offer, target, reply)
    }

    fn profile_data(&mut self, offer: &Offer, data: &[u8], from: Muid, reply: &mut Vec<u8>) {
        self.plugin.profile_data(offer, data, from, reply);
    }

    /// Queues the report for a block, which sends it to the port that
    /// asked, or returns `false` when the queue is full.
    fn report(&mut self, request: &ReportRequest) -> bool {
        let To::Port(port) = self.to else {
            return false;
        };
        self.queues.reports.push(request, port, self.queued)
    }

    /// Passes the plugin the current preset's place among the factory
    /// presets, when the current preset is a factory preset.
    fn programs(&self, programs: &mut Programs) {
        let factory = self.saved.marks().current_factory(&P::PRESETS);
        self.plugin.programs(programs, factory);
    }

    /// Passes the plugin the list holding the controllers that it declares,
    /// copied into the strings that the list kept, with each that a profile
    /// claims limited to where the profile is on, for it to change.
    fn controllers(&self, controllers: &mut Controllers) {
        controllers.copy_from(self.declared);
        limit_claimed(controllers, self.offers);
        self.plugin.controllers(controllers);
    }
}
