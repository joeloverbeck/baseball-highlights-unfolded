//! Triple hit routes (extension seam for #88's four triple families).
use super::{HitRoute, PresentationRng, RouteContext};

pub(super) fn plan(_ctx: RouteContext<'_>, _rng: &mut PresentationRng) -> Option<HitRoute> {
    None
}
