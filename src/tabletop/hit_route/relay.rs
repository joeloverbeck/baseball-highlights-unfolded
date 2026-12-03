//! The two-throw handoff shared by triples and inside-the-park home runs.

use super::{BallLeg, GloveAppearance, LegKind, POCKET_HOLD_SECS};
use bevy::prelude::Vec3;

pub(super) struct RelayThrow {
    pub(super) pocket: Vec3,
    pub(super) duration: f32,
    pub(super) lift_m: f32,
}

impl RelayThrow {
    fn depart_after(&self, arrival: BallLeg) -> BallLeg {
        BallLeg {
            kind: LegKind::Throw,
            start: arrival.end,
            end: self.pocket,
            lift_m: self.lift_m,
            start_time: arrival.end_time() + POCKET_HOLD_SECS,
            duration: self.duration,
        }
    }
}

pub(super) struct GloveApproach {
    pub(super) from: Vec3,
    pub(super) lead_secs: f32,
}

pub(super) struct CutoffRelay {
    pub(super) to_cutoff: RelayThrow,
    pub(super) to_receiver: RelayThrow,
}

impl CutoffRelay {
    /// Time from the pickup catch through the catch at the final receiver.
    pub(super) fn duration(&self) -> f32 {
        2.0 * POCKET_HOLD_SECS + self.to_cutoff.duration + self.to_receiver.duration
    }

    pub(super) fn append(
        &self,
        legs: &mut Vec<BallLeg>,
        pickup: BallLeg,
        first_contact: f32,
        outfielder: GloveApproach,
        cutoff_from: Vec3,
        receiver: GloveApproach,
    ) -> (Vec<GloveAppearance>, f32) {
        let to_cutoff = self.to_cutoff.depart_after(pickup);
        let to_receiver = self.to_receiver.depart_after(to_cutoff);
        let pickup_time = pickup.end_time();
        let cutoff_catch = to_cutoff.end_time();
        let receiver_catch = to_receiver.end_time();
        let end_time = receiver_catch + 0.18;
        legs.extend([pickup, to_cutoff, to_receiver]);

        let gloves = vec![
            GloveAppearance {
                approach_from: outfielder.from,
                pocket_pos: pickup.end,
                face_target: Vec3::ZERO,
                appear_time: (pickup_time - outfielder.lead_secs).max(first_contact),
                catch_time: pickup_time,
                hide_time: to_cutoff.start_time + 0.24,
                pocket_occlude_until: Some(to_cutoff.start_time),
            },
            GloveAppearance {
                approach_from: cutoff_from,
                pocket_pos: to_cutoff.end,
                face_target: to_cutoff.start,
                appear_time: (cutoff_catch - 0.38).max(to_cutoff.start_time),
                catch_time: cutoff_catch,
                hide_time: to_receiver.start_time + 0.24,
                pocket_occlude_until: Some(to_receiver.start_time),
            },
            GloveAppearance {
                approach_from: receiver.from,
                pocket_pos: to_receiver.end,
                face_target: to_receiver.start,
                appear_time: (receiver_catch - receiver.lead_secs).max(to_receiver.start_time),
                catch_time: receiver_catch,
                hide_time: end_time,
                pocket_occlude_until: Some(end_time),
            },
        ];
        (gloves, end_time)
    }
}
