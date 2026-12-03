//! Home run hit routes (extension seam for #89's six home run families).
use super::{HitRoute, PresentationRng, RouteContext};

pub(super) fn plan(_ctx: RouteContext<'_>, _rng: &mut PresentationRng) -> Option<HitRoute> {
    None
}
