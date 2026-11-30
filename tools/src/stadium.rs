//! The readings of `scripts/native_stadium.py` that the game-two route imports: the
//! park and the six hand faces of the selected 1920 × 1080 match study, a face's
//! frame and its gold action, and the anchored, rendered stadium. The study's boxes
//! are that route's independent readings; nothing comes from the game's layout.
use crate::{
    checks::{Bounds, GOLD, design_rect, more_colours_than, pixel, round},
    market::{FRAME, FaceBox, row_runs},
    pillow::crop_resize,
};
use anyhow::{Result, ensure};
use image::RgbImage;

/// The board around the park.
pub const BOARD: [u8; 3] = [21, 40, 47];

/// Python's `geometry(size)`: where the match study puts the stadium at a size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// The match study's scale.
    pub scale: f64,
    /// The park.
    pub park: Bounds,
    /// The six hand faces, the top row's three left to right and then the bottom row's.
    pub hand_faces: [FaceBox; 6],
}

/// Python's `geometry(size)`.
pub fn geometry(size: (u32, u32)) -> Geometry {
    let (width, height) = size;
    let scale = f64::min(f64::from(width) / 1920.0, f64::from(height) / 1080.0);
    let park = design_rect(size, 39.0, 155.0, 1073.0, 758.0);
    let hand_faces = std::array::from_fn(|index| {
        let (x, y) = (
            [1130.0, 1382.0, 1634.0][index % 3],
            [258.0, 633.0][index / 3],
        );
        FaceBox::from(design_rect(size, x, y, x + 222.0, y + 309.0))
    });
    Geometry {
        scale,
        park,
        hand_faces,
    }
}

/// Python's `faces_visible`: each face's top frame shows, a run of the frame colour
/// no more than 22 study pixels short of the face's width, on one of its first rows.
pub fn faces_visible(image: &RgbImage, faces: &[FaceBox], scale: f64) -> bool {
    faces.iter().all(|face| {
        let minimum = (face.right - face.left) - round(22.0 * scale);
        (face.top..=face.top + round(3.0 * scale))
            .any(|y| !row_runs(image, y, FRAME, minimum, Some((face.left, face.right))).is_empty())
    })
}

/// Python's `action_span`: the first and one past the last gold row in the column a
/// fifth across `face`, 17 to 55 study pixels below it.
pub fn action_span(image: &RgbImage, face: FaceBox, scale: f64) -> Option<(i64, i64)> {
    let x = face.left + (face.right - face.left) / 5;
    let painted: Vec<i64> = (face.bottom + round(17.0 * scale)..face.bottom + round(55.0 * scale))
        .filter(|&y| pixel(image, (x, y)) == Some(GOLD))
        .collect();
    Some((*painted.first()?, painted.last()? + 1))
}

/// Python's `harbor_rendered`: the park, shrunk to 32 × 16 as Pillow shrinks it,
/// has more than 16 colours.
pub fn harbor_rendered(image: &RgbImage, park: Bounds) -> bool {
    more_colours_than(&crop_resize(image, park, (32, 16)), (0, 0), (32, 16), 16)
}

/// Python's `check_park`: the board shows just outside each edge of the park and not
/// just inside it, and the art inside is rendered.
pub fn check_park(image: &RgbImage, park: Bounds) -> Result<()> {
    let (x, y, right, bottom) = park;
    let (x, y, right, bottom): (i64, i64, i64, i64) =
        (x.into(), y.into(), right.into(), bottom.into());
    let (mid_x, mid_y) = ((x + right) / 2, (y + bottom) / 2);
    let sample = |points: [(i64, i64); 4]| points.map(|point| pixel(image, point));
    let expected = sample([
        (x - 2, mid_y),
        (mid_x, y - 2),
        (right + 2, mid_y),
        (mid_x, bottom + 2),
    ]);
    let actual = sample([
        (x + 2, mid_y),
        (mid_x, y + 2),
        (right - 2, mid_y),
        (mid_x, bottom - 2),
    ]);
    let tuple = |pixels: [Option<[u8; 3]>; 4]| {
        let pixels = pixels.map(|pixel| match pixel {
            Some([red, green, blue]) => format!("({red}, {green}, {blue})"),
            None => "outside".to_owned(),
        });
        format!("({})", pixels.join(", "))
    };
    ensure!(
        expected.iter().all(|&pixel| pixel == Some(BOARD))
            && actual
                .iter()
                .all(|&pixel| pixel.is_some() && pixel != Some(BOARD)),
        "The rendered stadium must fill the 1034 × 603 design bounds, sampled {} / {}",
        tuple(expected),
        tuple(actual)
    );
    ensure!(
        harbor_rendered(image, park),
        "The stadium art must be rendered inside its viewport"
    );
    Ok(())
}
