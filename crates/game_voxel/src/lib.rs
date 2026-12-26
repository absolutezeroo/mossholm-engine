//! Pure voxel data: coordinates (`ChunkPos`, `BlockPos`, fixed-point `SubBlockPos`), `BlockId`,
//! paletted chunk storage, meshing, ambient occlusion and the block raycast.
//! No Bevy, to stay fast to build and test.
//!
//! Format and conventions: `docs/adr/0005-chunk-format.md`, rules: `crates/game_voxel/AGENTS.md`.

mod appearance;
mod cell;
mod chunk;
mod far;
mod fluid;
mod interact;
mod item;
mod light;
mod mesher;
mod mining;
mod motion;
mod registry;
mod shape;
mod spatial;
mod surface;
mod tiles;

pub use appearance::{
    Away, BlockAppearance, BlockAppearances, Ease, EaseCurve, FINE_TURN_COS_SIN, FINE_TURNS,
    FaceFlags, FaceTexture, FluidLook, LyingAppearances, MAX_CHUNK_MODEL_QUADS, MAX_MODEL_QUADS,
    MAX_MOVING_BOXES, MAX_MOVING_PARTS, MAX_OFFSET, MAX_POSES, MAX_TINTS, MISSING_TEXTURE_LAYER,
    MODEL_NORMAL_UNITS, MODEL_UNITS, MOVING_PHASES, MOVING_UNITS, ModelCorner, ModelFace,
    ModelLooks, ModelQuad, ModelState, Moved, MovingBox, MovingLooks, MovingRender, MovingState,
    NumberedFace, Offset, Pose, PoseClip, PoseKey, Stance, VariantAppearances, moving_phase,
    random_quarter_turns,
};
pub use cell::Cell;
pub use chunk::codec::{CHUNK_FORMAT_VERSION, DecodeError, MAX_ENCODED_CHUNK_LEN};
pub use chunk::columns::ColumnMask;
pub use chunk::compression::{CHUNK_ZSTD_LEVEL, CompressError, MAX_COMPRESSED_CHUNK_LEN};
pub use chunk::connectivity::{FaceConnectivity, face_connectivity};
pub use chunk::removal::{RemovedBlocks, RemovedFluids, remove_blocks, remove_fluids};
pub use chunk::storage::{BlockId, ChunkRevision, ChunkStorage, Paletted};
pub use chunk::supports::{SupportNeeds, SupportScan, scan_supports};
pub use far::{
    MAX_COMPRESSED_TILE_LEN, MAX_ENCODED_TILE_LEN, MAX_TILE_LEVEL, MIN_TILE_LEVEL, SurfaceTile,
    TILE_FORMAT_VERSION, TILE_SAMPLE_COUNT, TILE_SAMPLES, TILE_ZSTD_LEVEL, TileDecodeError,
    TileKey, Top, Under, is_seen_from_afar,
};
pub use fluid::{
    FLUID_FALLING, FLUID_LEVEL, FluidLayerError, FluidMotion, FluidState, MAX_FLUID_HALF_LIFE_MS,
    MAX_FLUID_LEVEL, MAX_FLUID_SPEED, check_fluid_layers,
};
pub use interact::{Interact, SneakPress};
pub use item::ItemTypeId;
pub use light::{
    CellSource, ChunkCells, ChunkLight, ChunkLightCells, ChunkSource, Dampening, Emission, Light,
    LightCell, LightHood, LightRegion, LightWorld, MAX_LIGHT_LEVEL, MAX_REGION_CELLS, SKY,
    blocker_columns, flood_light, is_sky_blocker, light_cell, reference_light,
};
pub use mesher::{
    ChunkBuckets, ChunkMesh, ChunkModels, ModelCell, MovingCell, Neighbourhood, PaddedChunk,
    SeenBottom, ShownCell, SurfaceSlice, mesh_greedy, mesh_known_empty, mesh_naive,
    mesh_surface_tile, most_box_faces, texture_axes,
};
pub use mining::{
    DEFAULT_WRONG_TOOL_PERCENT, MAX_MINING_PERCENT, MAX_MINING_TICKS, MIN_MINING_PERCENT, Mining,
    Tool,
};
pub use motion::{
    Carry, Drag, Lift, MAX_DRAG_SPEED, MAX_LIFT_REACH, MAX_LIFT_TIME_MS, MAX_MOTION_SPEED, Motion,
};
pub use registry::{
    AIR_NAME, BlockDef, BlockFlags, BlockNameRow, BlockRegistry, BlockTagDef, BlockType,
    BlockTypeDef, Branching, EMPTY_SHAPE, FULL_SHAPE, LEGACY_AIR_NAMES, Loss, MAX_BLOCK_NAME_LEN,
    MAX_JOINS, MAX_PART_DISTANCE, MAX_PARTS, MAX_PROPERTIES, MAX_SNAPSHOT_COMPRESSED_LEN,
    MAX_SNAPSHOT_LEN, MAX_STATES_PER_BLOCK, MultiCell, PART, PropertyDef, PropertyId,
    RegistryError, Remains, RowState, SUPPORT_FULL, SUPPORT_NONE, ShapeSet, ShapeTables, StateKey,
    StateKeyError, TooManyShapes, TypeError, ValueAlias, is_air_name, is_valid_name,
    is_valid_name_part,
};
pub use shape::{
    ALL_FACES, Box16, CONNECTION_FACES, CONNECTION_VARIANTS, CellTurn, Corner, CornerShapes,
    FaceSupport, Footprint, GRID, MAX_BOXES_PER_SHAPE, MAX_BRANCH_RADIUS, MAX_COLLISION_TOP, Need,
    Shape, ShapeError, ShapeVariant, StateShapes, axis_face, branch_arm_face, branch_boxes,
    branch_core_axis, face_axis, plane_axes,
};
pub use spatial::coords::{
    BlockPos, CHUNK_SIZE, CHUNK_VOLUME, ChunkPos, LocalPos, WORLD_HALF_EXTENT, WORLD_MAX_Y,
    WORLD_MIN_Y,
};
pub use spatial::fixed::{Aabb, SUB_BLOCK_SHIFT, SUB_BLOCK_UNITS, SubBlockPos};
pub use spatial::raycast::{Face, RayCell, RayHit, raycast, raycast_cells};
pub use surface::{
    Climb, MAX_BOUNCE, MAX_BOUNCE_HEIGHT, MAX_CLIMB_SPEED, MAX_SLIP, MAX_SURFACE_FACTOR, MIN_SLIP,
    NEUTRAL_FACTOR, NO_BOUNCE_CAP, Surface,
};
pub use tiles::{FULL_TILES, JoinedSides, Joins, SIDE_STEPS, TileMethod, Tiled};
