//! The watersheds of the world, and the watercourses in them.

use game_worldgen::WorldGenerator;

/// The node of a place in the sea.
const SEA: u32 = u32::MAX;

/// The blocks between two nodes (u32, 0 for a world without watercourses) and how many there are (u32); for each,
/// row by row from the north-west, the node it drains to (u32); then each piece of watercourse: where it
/// begins and ends (four i32) and its width there (f32).
pub(super) fn sheds(
    world: &WorldGenerator,
    out: &mut Vec<u8>,
) -> Result<(), std::num::TryFromIntError> {
    let (Some(sheds), Some(courses)) = (world.watersheds(), world.courses()) else {
        out.extend([0; 8]);
        return Ok(());
    };
    out.extend(sheds.grid().to_le_bytes());
    out.extend(u32::try_from(sheds.outlets().len())?.to_le_bytes());
    for outlet in sheds.outlets() {
        out.extend(outlet.unwrap_or(SEA).to_le_bytes());
    }
    for reach in courses.reaches() {
        for at in [reach.from.x, reach.from.z, reach.to.x, reach.to.z] {
            out.extend(at.to_le_bytes());
        }
        out.extend(reach.to.width.to_le_bytes());
    }
    Ok(())
}
