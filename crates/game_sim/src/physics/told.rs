//! The state of a body moved by [`step_player`](crate::step_player), as it is told of a creature (ADR 0096):
//! whole, so that both sides step it alike from there on.

use game_protocol::{CreatureState, WirePosture};

use crate::physics::body::Posture;
use crate::physics::player::{MoveAbilities, MoveState, PlayerState};

impl From<PlayerState> for CreatureState {
    /// All of it but the abilities, which are the same for all ([`MoveAbilities::OF_CREATURES`]).
    fn from(state: PlayerState) -> Self {
        let MoveState {
            on_ground,
            coyote_ticks,
            jump_buffer_ticks,
            prev_buttons,
            prev_modes,
            jumping,
        } = state.movement;
        Self {
            pos: state.pos,
            vel: state.vel,
            posture: match state.posture {
                Posture::Standing => WirePosture::Standing,
                Posture::Sneaking => WirePosture::Sneaking,
                Posture::Swimming => WirePosture::Swimming,
                Posture::Flying => WirePosture::Flying,
            },
            on_ground,
            jumping,
            coyote_ticks,
            jump_buffer_ticks,
            prev_buttons,
            prev_modes,
        }
    }
}

impl From<CreatureState> for PlayerState {
    fn from(state: CreatureState) -> Self {
        Self {
            pos: state.pos,
            vel: state.vel,
            movement: MoveState {
                on_ground: state.on_ground,
                coyote_ticks: state.coyote_ticks,
                jump_buffer_ticks: state.jump_buffer_ticks,
                prev_buttons: state.prev_buttons,
                prev_modes: state.prev_modes,
                jumping: state.jumping,
            },
            abilities: MoveAbilities::OF_CREATURES,
            posture: match state.posture {
                WirePosture::Standing => Posture::Standing,
                WirePosture::Sneaking => Posture::Sneaking,
                WirePosture::Swimming => Posture::Swimming,
                WirePosture::Flying => Posture::Flying,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::SubBlockPos;

    use super::*;

    #[test]
    fn what_is_told_is_the_whole_state() {
        for posture in [
            Posture::Standing,
            Posture::Sneaking,
            Posture::Swimming,
            Posture::Flying,
        ] {
            let state = PlayerState {
                pos: SubBlockPos::new(1, -2, 3),
                vel: SubBlockPos::new(-4, 5, -6),
                movement: MoveState {
                    on_ground: true,
                    coyote_ticks: 7,
                    jump_buffer_ticks: 8,
                    prev_buttons: 9,
                    prev_modes: 1,
                    jumping: true,
                },
                abilities: MoveAbilities::OF_CREATURES,
                posture,
            };
            assert_eq!(PlayerState::from(CreatureState::from(state)), state);
        }
    }
}
