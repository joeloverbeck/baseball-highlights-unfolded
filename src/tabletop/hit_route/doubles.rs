//! Double hit routes (extension seam for #87's six double families).
use super::{HitRoute, PresentationRng, RouteContext};

pub(super) fn plan(_ctx: RouteContext<'_>, _rng: &mut PresentationRng) -> Option<HitRoute> {
    None
}
