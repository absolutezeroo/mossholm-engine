//! The text of the panel of merging: pure formatting of a [`ChunkMerging`] and a [`FaceMerging`].

use super::report::{ChunkMerging, FaceMerging, words};
use crate::debug::overlay::lines::face_name;
use crate::debug_options::MergeColors;
use game_voxel::Face;

pub fn report_lines(
    whole: Option<&ChunkMerging>,
    aimed: Option<&FaceMerging>,
    colors: &MergeColors,
) -> Vec<String> {
    let Some(whole) = whole else {
        return vec!["Merged faces: counting, or nothing drawn here".to_owned()];
    };
    let [x, y, z] = whole.chunk;
    let each = whole.faces as f64 / whole.quads.max(1) as f64;
    let mut lines = vec![
        format!("Merged faces of chunk {x} {y} {z}"),
        format!(
            "  {} faces in {} quads, {each:.1} each",
            whole.faces, whole.quads
        ),
        format!("  {} quads of shapes and fluids, grey", whole.others),
        "Stopped by, in blocks of side:".to_owned(),
    ];
    // What stops nothing is said too: a zero is an answer.
    lines.extend(whole.stopped.iter().map(|stopped| {
        format!(
            "  {:<20}{:>6}  {}",
            words(stopped.by),
            stopped.blocks,
            colors.name(stopped.by)
        )
    }));
    match aimed {
        None => lines.push("Aimed at: no face of a full cube".to_owned()),
        Some(aimed) => lines.extend(face_lines(aimed)),
    }
    lines
}

fn face_lines(aimed: &FaceMerging) -> Vec<String> {
    let [x, y, z] = aimed.span;
    let mut lines = vec![
        format!("Aimed at: {}, {}", aimed.block, face_name(aimed.face)),
        format!("  merged over {x} x {y} x {z}, and stopped"),
    ];
    for toward in Face::ALL {
        let parts = aimed.sides.iter().filter(|side| side.toward == toward);
        let parts: Vec<String> = parts
            .map(|side| {
                let past = side.beyond.as_ref();
                let past = past.map_or_else(String::new, |name| format!(" ({name})"));
                format!("{} {}{past}", side.blocks, words(side.stopped_by))
            })
            .collect();
        if !parts.is_empty() {
            lines.push(format!("  {:<12}{}", face_name(toward), parts.join(", ")));
        }
    }
    lines
}
