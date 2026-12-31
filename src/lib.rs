//! Full sandboxed WebAssembly Rust/Horizon port of Ex Deorum 5.1 (`GPL-3.0-only`).
//!
//! Pure `horizon-mod-api` (no OS/FFI crates, no `[[native.mixin]]`) targeting
//! Desktop (Windows / Linux / macOS), Android (ARM64 / Vulkan), and best-effort iOS.

pub mod barrel;
pub mod catalog;
pub mod config;
pub mod crucible;
pub mod machines;
pub mod recipe_data;
pub mod rules;
pub mod sieve;
pub mod waila;
#[cfg(test)]
mod rules_tests;

use std::collections::{BTreeMap, HashMap};
use std::sync::{OnceLock, RwLock};

use mod_api::{
    ActiveEffect, Block, BlockDropsEvent, BlockShapes, BlockStateProperty, BlockUpdateFlags,
    BlocksEvent, Compound,
    Config, ConfigKind, ConfigLoadingEvent, ConfigReloadingEvent, EntityTickListenedEvent,
    EntityTickPostEvent, Flow, FluidModel, Hand, Hooks, HostSide, Identifier, InteractionResult, Item,
    ItemDrop, ItemKey, ItemStack, ItemsEvent, LevelHost, LevelRef, ModContainer, ModEnergyBuffer,
    ModFluidTanks, PlayerBreakSpeedEvent, PlayerDestroyedBlockEvent, PlayerRef,
    RegisterConfigsEvent, RegisterFluidModelsEvent, Registrar, RegistrationContext,
    RightClickItemEvent, ServerHost, SoundSource, Tag, UseItemOnBlockEvent,
};

use crate::barrel::BarrelPart;
use crate::catalog::{
    BLOCK_PATHS, NON_BLOCK_ITEM_PATHS, block_base_template, block_hardness, is_barrel_path,
    is_compressed_hammer_id, is_compressed_sieve_path, is_crook_id, is_hammer_id, is_sieve_path,
    is_water_crucible_path, tool_durability, watering_can_capacity, watering_can_radius,
};
use crate::config::{DEFAULT_CONFIG_TOML, GameplayConfig};
use crate::crucible::CruciblePart;
use crate::machines::{EndCakePart, InfestedLeavesPart, MechanicalHammerPart, MechanicalSievePart};
use crate::rules::{
    INFESTED_MAX_PROGRESS, Rng, find_compressed_hammer_recipe, find_crook_drops,
    find_hammer_recipe, roll_amount, roll_infested_leaves_string,
};
use crate::sieve::{NBT_MESH, SievePart};

static CONFIG: RwLock<Option<GameplayConfig>> = RwLock::new(None);
static ITEM_ID_BY_KEY: OnceLock<HashMap<ItemKey, String>> = OnceLock::new();
static ITEM_KEY_BY_ID: OnceLock<BTreeMap<String, ItemKey>> = OnceLock::new();

fn lookup_cached_item_key(id: &str) -> Option<ItemKey> {
    ITEM_KEY_BY_ID.get()?.get(id).copied()
}

pub fn lookup_cached_item_id(key: ItemKey) -> Option<&'static str> {
    ITEM_ID_BY_KEY.get()?.get(&key).map(String::as_str)
}

fn host_item_key(host: &dyn mod_api::Host, id: &str) -> Option<ItemKey> {
    let ident = Identifier::parse(id).ok()?;
    host.item_key(&ident)
}

pub fn current_config() -> GameplayConfig {
    CONFIG
        .read()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_default()
}

pub fn apply_config_text(text: &str) {
    let parsed = GameplayConfig::parse(text);
    if let Ok(mut g) = CONFIG.write() {
        *g = Some(parsed);
    }
}

/// Exact shapes translated from decompiled Java classes.
const SIEVE_SHAPE: &[[f64; 6]] = &[
    [0.0, 0.6875, 0.0, 1.0, 1.0, 1.0],
    [0.0625, 0.0, 0.0625, 0.125, 0.6875, 0.125],
    [0.875, 0.0, 0.0625, 0.9375, 0.6875, 0.125],
    [0.0625, 0.0, 0.875, 0.125, 0.6875, 0.9375],
    [0.875, 0.0, 0.875, 0.9375, 0.6875, 0.9375],
];
const BARREL_SHAPE: [f64; 6] = [0.0625, 0.0, 0.0625, 0.9375, 1.0, 0.9375];
const END_CAKE_SHAPE: [f64; 6] = [0.0625, 0.0, 0.0625, 0.9375, 0.5, 0.9375];

/// Result of attempting to scoop a world fluid source block with an empty bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FluidPickup {
    pub filled_item: &'static str,
    pub sound: &'static str,
}

/// Pure mapping for picking up a world fluid source block with an empty bucket.
///
/// `fluid_level` is the block's `level` state property (`None` when absent, `Some("0")` for source).
pub fn match_fluid_pickup(
    held_item: &str,
    target_block: &str,
    fluid_level: Option<&str>,
) -> Option<FluidPickup> {
    if !matches!(fluid_level, None | Some("0")) {
        return None;
    }
    match (held_item, target_block) {
        ("exdeorum:porcelain_bucket", "minecraft:water") => Some(FluidPickup {
            filled_item: "exdeorum:porcelain_water_bucket",
            sound: "minecraft:item.bucket.fill",
        }),
        ("exdeorum:porcelain_bucket", "minecraft:lava") => Some(FluidPickup {
            filled_item: "exdeorum:porcelain_lava_bucket",
            sound: "minecraft:item.bucket.fill_lava",
        }),
        ("exdeorum:porcelain_bucket", "exdeorum:witch_water") => Some(FluidPickup {
            filled_item: "exdeorum:porcelain_witch_water_bucket",
            sound: "minecraft:item.bucket.fill",
        }),
        ("minecraft:bucket", "exdeorum:witch_water") => Some(FluidPickup {
            filled_item: "exdeorum:witch_water_bucket",
            sound: "minecraft:item.bucket.fill",
        }),
        _ => None,
    }
}

/// Compute normalized world look direction from entity `[yaw_deg, pitch_deg]`.
pub fn look_direction(yaw_deg: f32, pitch_deg: f32) -> [f64; 3] {
    let yaw = (yaw_deg as f64).to_radians();
    let pitch = (pitch_deg as f64).to_radians();
    let cp = pitch.cos();
    [-yaw.sin() * cp, -pitch.sin(), yaw.cos() * cp]
}

fn is_fluid_source_block(sh: &dyn ServerHost, level: LevelRef, pos: [i32; 3], bid: &str) -> bool {
    let Some(state) = level.block_state(sh, pos) else {
        return false;
    };
    if let Some(src_state) = sh.block_state_id(&format!("{bid}[level=0]")) {
        return state == src_state;
    }
    // Fallback when a fluid block declares no `level` property: accept its default state.
    if let Some(bk) = sh.block_key(bid)
        && let Some(def_state) = sh.block_state_default(bk)
    {
        return state == def_state;
    }
    false
}

fn set_held_stack(sh: &mut dyn ServerHost, player: PlayerRef, hand: Hand, stack: Option<ItemStack>) {
    match hand {
        Hand::Main => {
            if let Some(slot) = player.selected_slot(sh) {
                let _ = player.set_inventory_slot(sh, slot as u32, stack);
            }
        }
        Hand::Off => {
            if let Some(living) = sh.living(player.entity()) {
                let _ = living.set_hand_item(sh, Hand::Off, stack);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn try_pickup_world_fluid(
    sh: &mut dyn ServerHost,
    level: LevelRef,
    player: PlayerRef,
    hand: Hand,
    held: &ItemStack,
    hid: &str,
    pos: [i32; 3],
    target_block: &str,
) -> bool {
    let is_source = is_fluid_source_block(sh, level, pos, target_block);
    let fluid_level = if is_source { Some("0") } else { Some("1") };
    let Some(pickup) = match_fluid_pickup(hid, target_block, fluid_level) else {
        return false;
    };
    let Some(air_key) = sh.block_key("minecraft:air") else {
        return false;
    };
    let Some(air_state) = sh.block_state_default(air_key) else {
        return false;
    };
    let Some(filled_key) = host_item_key(sh, pickup.filled_item) else {
        return false;
    };
    let Some(filled_stack) = ItemStack::new(filled_key, 1) else {
        return false;
    };

    let _ = level.set_block(sh, pos, air_state, BlockUpdateFlags::CLIENTS);
    if player.game_mode(sh) != Some(mod_api::GameMode::Creative) {
        if held.count() <= 1 {
            set_held_stack(sh, player, hand, Some(filled_stack));
        } else {
            set_held_stack(sh, player, hand, held.clone().shrink(1));
            if player.give_stack(sh, filled_stack.clone()).is_err() {
                let _ = level.pop_resource(sh, pos, filled_stack);
            }
        }
    }
    let at = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5];
    level.play_sound(sh, pickup.sound, at, SoundSource::Blocks, 1.0, 1.0);
    true
}

fn raycast_fluid_source(
    sh: &dyn ServerHost,
    level: LevelRef,
    player: PlayerRef,
    hid: &str,
) -> Option<([i32; 3], String)> {
    let entity = player.entity();
    let pos = entity.position(sh)?;
    let rot = entity.rotation(sh)?;
    let eye_h = if entity.is_crouching(sh).unwrap_or(false)
        || entity.is_shift_key_down(sh).unwrap_or(false)
    {
        1.27
    } else {
        1.62
    };
    let origin = [pos[0], pos[1] + eye_h, pos[2]];
    let dir = look_direction(rot[0], rot[1]);

    let max_dist = 5.0_f64;
    let step = 0.15_f64;
    let mut dist = 0.0_f64;
    let mut last_pos: Option<[i32; 3]> = None;

    while dist <= max_dist {
        let p = [
            (origin[0] + dir[0] * dist).floor() as i32,
            (origin[1] + dir[1] * dist).floor() as i32,
            (origin[2] + dir[2] * dist).floor() as i32,
        ];
        if last_pos != Some(p) {
            last_pos = Some(p);
            if let Some(blk) = level.block(sh, p) {
                let bid = blk.id(sh);
                if matches!(
                    bid.as_str(),
                    "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
                ) {
                    // continue marching
                } else if matches!(
                    bid.as_str(),
                    "minecraft:water" | "minecraft:lava" | "exdeorum:witch_water"
                ) {
                    if is_fluid_source_block(sh, level, p, &bid)
                        && match_fluid_pickup(hid, &bid, Some("0")).is_some()
                    {
                        return Some((p, bid));
                    }
                    // Flowing or non-matching fluid: keep marching toward a source block.
                } else {
                    // Solid block blocks line of sight.
                    return None;
                }
            }
        }
        dist += step;
    }
    None
}

#[derive(Default)]
pub struct ExDeorum;

#[mod_api::horizon_mod]
impl Hooks for ExDeorum {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        let mut sieve_ids = Vec::new();
        let mut barrel_ids = Vec::new();
        let mut crucible_ids = Vec::new();

        for p in BLOCK_PATHS {
            let full = format!("exdeorum:{p}");
            if is_sieve_path(p) || is_compressed_sieve_path(p) {
                sieve_ids.push(full);
            } else if is_barrel_path(p) {
                barrel_ids.push(full);
            } else if is_water_crucible_path(p) || *p == "porcelain_crucible" {
                crucible_ids.push(full);
            }
        }

        let sieve_refs: Vec<&str> = sieve_ids.iter().map(String::as_str).collect();
        let sieve_be = r.block_entity_type("sieve").blocks(&sieve_refs).build();
        let _ = r.block_entity_part(&sieve_be, SievePart);

        let barrel_refs: Vec<&str> = barrel_ids.iter().map(String::as_str).collect();
        let barrel_be = r.block_entity_type("barrel").blocks(&barrel_refs).build();
        let _ = r.block_entity_part(&barrel_be, BarrelPart);
        for bid in &barrel_ids {
            let bkey = r.block_key(bid);
            let mut tanks = ModFluidTanks::default();
            tanks.tanks = vec![1000];
            tanks.faces = [vec![0], vec![0], vec![0], vec![0], vec![0], vec![0]];
            tanks.inputs = vec![0];
            tanks.outputs = vec![0];
            tanks.filters = vec![vec![
                "minecraft:water".to_owned(),
                "minecraft:lava".to_owned(),
                "exdeorum:witch_water".to_owned(),
            ]];
            r.block_fluids(&bkey, tanks);
        }

        let crucible_refs: Vec<&str> = crucible_ids.iter().map(String::as_str).collect();
        let crucible_be = r
            .block_entity_type("crucible")
            .blocks(&crucible_refs)
            .build();
        let _ = r.block_entity_part(&crucible_be, CruciblePart);
        for cid in &crucible_ids {
            let ckey = r.block_key(cid);
            let allowed = if cid == "exdeorum:porcelain_crucible" {
                vec!["minecraft:lava".to_owned()]
            } else {
                vec!["minecraft:water".to_owned()]
            };
            let mut tanks = ModFluidTanks::default();
            tanks.tanks = vec![4000];
            tanks.faces = [vec![0], vec![0], vec![0], vec![0], vec![0], vec![0]];
            tanks.inputs = vec![0];
            tanks.outputs = vec![0];
            tanks.filters = vec![allowed];
            r.block_fluids(&ckey, tanks);
        }

        let infested_be = r
            .block_entity_type("infested_leaves")
            .blocks(&["exdeorum:infested_leaves"])
            .build();
        let _ = r.block_entity_part(&infested_be, InfestedLeavesPart);

        let mh_be = r
            .block_entity_type("mechanical_hammer")
            .blocks(&["exdeorum:mechanical_hammer"])
            .build();
        let _ = r.block_entity_part(&mh_be, MechanicalHammerPart);
        let mh_key = r.block_key("exdeorum:mechanical_hammer");
        r.block_container(
            &mh_key,
            ModContainer {
                slots: 9,
                faces: [vec![2], vec![0], vec![0], vec![0], vec![0], vec![0]],
                inputs: vec![0, 1],
                outputs: vec![2],
                menu: Some("exdeorum:mechanical_hammer".to_owned()),
            },
        );
        r.block_energy(
            &mh_key,
            ModEnergyBuffer {
                capacity: 40_000,
                max_insert: 4_000,
                max_extract: 40,
                insert_faces: [true; 6],
                extract_faces: [false; 6],
            },
        );

        let ms_be = r
            .block_entity_type("mechanical_sieve")
            .blocks(&["exdeorum:mechanical_sieve"])
            .build();
        let _ = r.block_entity_part(&ms_be, MechanicalSievePart);
        let ms_key = r.block_key("exdeorum:mechanical_sieve");
        let ms_outputs: Vec<usize> = (2..22).collect();
        r.block_container(
            &ms_key,
            ModContainer {
                slots: 27,
                faces: [
                    ms_outputs.clone(),
                    vec![0],
                    vec![0],
                    vec![0],
                    vec![0],
                    vec![0],
                ],
                inputs: vec![0, 1],
                outputs: ms_outputs,
                menu: Some("exdeorum:mechanical_sieve".to_owned()),
            },
        );
        r.block_energy(
            &ms_key,
            ModEnergyBuffer {
                capacity: 40_000,
                max_insert: 4_000,
                max_extract: 40,
                insert_faces: [true; 6],
                extract_faces: [false; 6],
            },
        );

        let end_cake_be = r
            .block_entity_type("end_cake")
            .blocks(&["exdeorum:end_cake"])
            .build();
        let _ = r.block_entity_part(&end_cake_be, EndCakePart);

        // Pre-cache item keys for zero-host-call lookups inside `block_drops`.
        let mut by_key = HashMap::new();
        let mut by_id = BTreeMap::new();
        let mut cache_item = |id: &str| {
            let k = r.item_key(id);
            by_key.insert(k, id.to_owned());
            by_id.insert(id.to_owned(), k);
        };
        for p in NON_BLOCK_ITEM_PATHS {
            cache_item(&format!("exdeorum:{p}"));
        }
        for id in [
            "exdeorum:dust",
            "exdeorum:crushed_blackstone",
            "exdeorum:crushed_deepslate",
            "exdeorum:crushed_end_stone",
            "exdeorum:crushed_netherrack",
            "exdeorum:silkworm",
            "minecraft:string",
            "minecraft:gravel",
            "minecraft:sand",
            "minecraft:red_sand",
            "minecraft:basalt",
            "minecraft:cobblestone",
            "minecraft:cobbled_deepslate",
            "minecraft:soul_sand",
            "minecraft:clay",
            "minecraft:dirt",
            "minecraft:oak_sapling",
            "minecraft:spruce_sapling",
            "minecraft:birch_sapling",
            "minecraft:jungle_sapling",
            "minecraft:acacia_sapling",
            "minecraft:dark_oak_sapling",
            "minecraft:mangrove_propagule",
            "minecraft:cherry_sapling",
            "minecraft:pale_oak_sapling",
        ] {
            cache_item(id);
        }
        let _ = ITEM_ID_BY_KEY.set(by_key);
        let _ = ITEM_KEY_BY_ID.set(by_id);
    }

    fn blocks(&self, _cx: &RegistrationContext, event: &mut BlocksEvent<'_>) {
        let sieve_shape = BlockShapes {
            properties: Vec::new(),
            values: BTreeMap::new(),
            default: Some(SIEVE_SHAPE.to_vec()),
        };
        let barrel_shape = BlockShapes {
            properties: Vec::new(),
            values: BTreeMap::new(),
            default: Some(vec![BARREL_SHAPE]),
        };
        let end_cake_shape = BlockShapes {
            properties: Vec::new(),
            values: BTreeMap::new(),
            default: Some(vec![END_CAKE_SHAPE]),
        };

        for path in BLOCK_PATHS {
            let mut block = Block::new(format!("exdeorum:{path}"), block_base_template(path));
            block.properties.hardness = Some(block_hardness(path));
            block.properties.explosion_resistance = Some(if path.starts_with("mechanical_") {
                1200.0
            } else {
                3.0
            });
            if is_sieve_path(path) || is_compressed_sieve_path(path) || *path == "mechanical_sieve" {
                block.properties.occludes = Some(false);
                block.shapes = Some(sieve_shape.clone());
                block.collision_shapes = Some(sieve_shape.clone());
            } else if is_barrel_path(path) {
                block.properties.occludes = Some(false);
                block.shapes = Some(barrel_shape.clone());
                block.collision_shapes = Some(barrel_shape.clone());
            } else if is_water_crucible_path(path)
                || *path == "porcelain_crucible"
                || *path == "unfired_porcelain_crucible"
            {
                block.properties.occludes = Some(false);
            } else if *path == "end_cake" {
                block.properties.occludes = Some(false);
                block.shapes = Some(end_cake_shape.clone());
                block.collision_shapes = Some(end_cake_shape.clone());
            } else if *path == "infested_leaves" {
                block.properties.occludes = Some(false);
            } else if *path == "mechanical_hammer" {
                block.state_properties.insert(
                    "facing".to_owned(),
                    BlockStateProperty::Enum {
                        values: vec![
                            "north".to_owned(),
                            "south".to_owned(),
                            "west".to_owned(),
                            "east".to_owned(),
                        ],
                    },
                );
                block
                    .state_properties
                    .insert("running".to_owned(), BlockStateProperty::Boolean);
                block
                    .default_state
                    .insert("facing".to_owned(), "north".to_owned());
                block
                    .default_state
                    .insert("running".to_owned(), "false".to_owned());
            }
            event.blocks.push(block);
        }
    }

    fn register_fluid_models(
        &self,
        _cx: &RegistrationContext,
        event: &mut RegisterFluidModelsEvent<'_>,
    ) {
        let mut model = FluidModel::default();
        model.fluid = "exdeorum:witch_water".into();
        model.still = Some("exdeorum:block/witch_water_still".into());
        model.flowing = Some("exdeorum:block/witch_water_flowing".into());
        event.models.push(model);
    }

    fn items(&self, _cx: &RegistrationContext, event: &mut ItemsEvent<'_>) {
        for path in NON_BLOCK_ITEM_PATHS {
            let full = format!("exdeorum:{path}");
            let template = if is_crook_id(&full) {
                "minecraft:wooden_hoe"
            } else if is_hammer_id(&full) || is_compressed_hammer_id(&full) {
                "minecraft:wooden_pickaxe"
            } else if *path == "cooked_silkworm" {
                "minecraft:cooked_cod"
            } else if path.contains("bucket") {
                "minecraft:bucket"
            } else {
                "minecraft:stick"
            };
            let mut item = Item::new(full.clone(), template);
            if path.ends_with("_mesh") {
                item.max_stack_size = Some(16);
            } else if watering_can_capacity(&full).is_some()
                || tool_durability(&full).is_some()
                || path.contains("bucket")
            {
                item.max_stack_size = Some(1);
            }
            event.items.push(item);
        }
    }

    fn block_drops(&self, level: &dyn LevelHost, event: &mut BlockDropsEvent<'_>) -> Flow {
        let Some(block_id) = level.state_block(event.state).map(str::to_owned) else {
            return Flow::Continue;
        };
        let tool_id = event.tool.and_then(|t| lookup_cached_item_id(t.item()));
        let drop_pos = [
            event.pos.x as f64 + 0.5,
            event.pos.y as f64 + 0.5,
            event.pos.z as f64 + 0.5,
        ];

        // 1. Infested leaves drop string scaled by infestation progress.
        if block_id == "exdeorum:infested_leaves" {
            let mut rng = Rng::new(
                (event.pos.x as u64).wrapping_mul(31)
                    ^ (event.pos.y as u64).wrapping_mul(17)
                    ^ (event.pos.z as u64).wrapping_mul(997),
            );
            let progress = event
                .block_entity
                .and_then(|be| level.block_entity_data(be))
                .or_else(|| level.block_entity_data_at([event.pos.x, event.pos.y, event.pos.z]))
                .and_then(|nbt| match nbt.get(&"ex_progress".into()) {
                    Some(Tag::Int(n)) => Some((*n).max(0) as u16),
                    _ => None,
                })
                .unwrap_or(INFESTED_MAX_PROGRESS);
            let is_crook = tool_id.is_some_and(is_crook_id);
            let is_bone_crook = tool_id == Some("exdeorum:bone_crook");
            let count = roll_infested_leaves_string(progress, is_crook, is_bone_crook, &mut rng);
            event.drops.clear();
            if count > 0
                && let Some(sk) = lookup_cached_item_key("minecraft:string")
                && let Some(stack) = ItemStack::new(sk, count)
            {
                event
                    .drops
                    .push(ItemDrop::new(stack, drop_pos, [0.0, 0.2, 0.0], 10));
            }
            return Flow::Continue;
        }

        let Some(tid) = tool_id else {
            return Flow::Continue;
        };

        // 2. Hammers & Compressed Hammers replace crushed block drops.
        let hammer_match = if is_compressed_hammer_id(tid) {
            find_compressed_hammer_recipe(&block_id)
        } else if is_hammer_id(tid) {
            find_hammer_recipe(&block_id)
        } else {
            None
        };
        if let Some((result_id, spec)) = hammer_match {
            let mut rng = Rng::new(
                (event.pos.x as u64).wrapping_mul(131)
                    ^ (event.pos.y as u64).wrapping_mul(19)
                    ^ (event.pos.z as u64).wrapping_mul(733),
            );
            let count = roll_amount(spec, &mut rng).max(1);
            if let Some(rk) = lookup_cached_item_key(result_id)
                && let Some(stack) = ItemStack::new(rk, count)
            {
                event.drops.clear();
                event
                    .drops
                    .push(ItemDrop::new(stack, drop_pos, [0.0, 0.2, 0.0], 10));
            }
            return Flow::Continue;
        }

        // 3. Crooks add bonus silkworm & sapling drops when breaking leaves.
        if is_crook_id(tid) {
            let bonus = find_crook_drops(&block_id);
            if !bonus.is_empty() {
                let mult = if tid == "exdeorum:bone_crook" {
                    2.0
                } else {
                    1.0
                };
                let mut rng = Rng::new(
                    (event.pos.x as u64).wrapping_mul(53)
                        ^ (event.pos.y as u64).wrapping_mul(71)
                        ^ (event.pos.z as u64).wrapping_mul(311),
                );
                for (chance, drop_id) in bonus {
                    if rng.next_f32() < (chance * mult).min(1.0)
                        && let Some(dk) = lookup_cached_item_key(drop_id)
                        && let Some(stack) = ItemStack::new(dk, 1)
                    {
                        event
                            .drops
                            .push(ItemDrop::new(stack, drop_pos, [0.0, 0.2, 0.0], 10));
                    }
                }
            }
        }

        Flow::Continue
    }

    fn player_destroyed_block(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerDestroyedBlockEvent,
    ) {
        // Drop any installed mesh when a player breaks a sieve.
        let Some(ref nbt) = event.block_entity else {
            return;
        };
        let Some(mesh_id) = SievePart::nbt_str(nbt, NBT_MESH) else {
            return;
        };
        let dim = host.dimension();
        if let Some(level) = host.level(dim)
            && let Some(mk) = host_item_key(host, &mesh_id)
            && let Some(stack) = ItemStack::new(mk, 1)
        {
            let _ = level.pop_resource(host, event.pos, stack);
        }
    }

    fn player_break_speed(&self, host: HostSide<'_>, event: &mut PlayerBreakSpeedEvent) -> Flow {
        let HostSide::Server(sh) = host else {
            return Flow::Continue;
        };
        let Some(player) = sh.player(u128::from(event.player)) else {
            return Flow::Continue;
        };
        let Some(slot) = player.selected_slot(sh) else {
            return Flow::Continue;
        };
        let Some(inv) = player.inventory_slots(sh) else {
            return Flow::Continue;
        };
        let Some((_, held)) = inv.into_iter().find(|(i, _)| *i == slot as u32) else {
            return Flow::Continue;
        };
        let hid = held.item().id(sh);
        if is_crook_id(&hid) {
            event.new_speed = event.original_speed.max(if hid == "exdeorum:bone_crook" {
                4.0
            } else {
                2.0
            });
        } else if is_hammer_id(&hid) || is_compressed_hammer_id(&hid) {
            event.new_speed = event.original_speed.max(3.5);
        }
        Flow::Continue
    }

    fn use_item_on_block(&self, host: HostSide<'_>, event: &mut UseItemOnBlockEvent<'_>) -> Flow {
        let HostSide::Server(sh) = host else {
            return Flow::Continue;
        };
        let Some(held) = event.click.stack.cloned() else {
            return Flow::Continue;
        };
        let hid = held.item().id(sh);
        let Some(player) = sh.player(event.click.player) else {
            return Flow::Continue;
        };
        let Some(level) = player.level(sh) else {
            return Flow::Continue;
        };
        let pos = event.click.pos;
        let Some(target_block) = level.block(sh, pos) else {
            return Flow::Continue;
        };
        let bid = target_block.id(sh);
        let at = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5];

        // 0. Bucket placement & pickup for Witch Water and Porcelain Buckets.
        let place_fluid = match hid.as_str() {
            "exdeorum:witch_water_bucket" => Some(("exdeorum:witch_water", "minecraft:bucket", "minecraft:item.bucket.empty")),
            "exdeorum:porcelain_witch_water_bucket" => Some(("exdeorum:witch_water", "exdeorum:porcelain_bucket", "minecraft:item.bucket.empty")),
            "exdeorum:porcelain_water_bucket" => Some(("minecraft:water", "exdeorum:porcelain_bucket", "minecraft:item.bucket.empty")),
            "exdeorum:porcelain_lava_bucket" => Some(("minecraft:lava", "exdeorum:porcelain_bucket", "minecraft:item.bucket.empty_lava")),
            _ => None,
        };
        if let Some((fluid_block, return_bucket, sound)) = place_fluid {
            let face = event.click.hit.face;
            let place_pos = [pos[0] + face[0], pos[1] + face[1], pos[2] + face[2]];
            let can_replace = level
                .block(sh, place_pos)
                .map(|b| {
                    let bname = b.id(sh);
                    bname == "minecraft:air"
                        || bname == "minecraft:cave_air"
                        || bname == "minecraft:void_air"
                        || bname == "minecraft:water"
                        || bname == "exdeorum:witch_water"
                })
                .unwrap_or(false);
            if can_replace
                && let Some(fk) = sh.block_key(fluid_block)
                && let Some(fstate) = sh.block_state_default(fk)
            {
                let _ = level.set_block(sh, place_pos, fstate, BlockUpdateFlags::CLIENTS);
                if player.game_mode(sh) != Some(mod_api::GameMode::Creative)
                    && let Some(slot) = player.selected_slot(sh)
                    && let Some(rk) = host_item_key(sh, return_bucket)
                {
                    let _ = player.set_inventory_slot(sh, slot as u32, ItemStack::new(rk, 1));
                }
                level.play_sound(sh, sound, at, SoundSource::Blocks, 1.0, 1.0);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
        }
        if try_pickup_world_fluid(sh, level, player, event.click.hand, &held, &hid, pos, &bid) {
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }

        // 1. Silkworm infests vanilla leaves.
        if hid == "exdeorum:silkworm"
            && bid.ends_with("_leaves")
            && bid != "exdeorum:infested_leaves"
            && let Some(inf_key) = sh.block_key("exdeorum:infested_leaves")
            && let Some(inf_state) = sh.block_state_default(inf_key)
        {
            let _ = level.set_block(sh, pos, inf_state, BlockUpdateFlags::CLIENTS);
            if let Some(slot) = player.selected_slot(sh) {
                let _ = player.set_inventory_slot(sh, slot as u32, held.shrink(1));
            }
            level.play_sound(
                sh,
                "minecraft:entity.silverfish.ambient",
                at,
                SoundSource::Blocks,
                0.7,
                1.3,
            );
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }

        // 2. Grass seeds / Mycelium spores / Nylium spores transform dirt or netherrack.
        let transform = match (hid.as_str(), bid.as_str()) {
            ("exdeorum:grass_seeds", "minecraft:dirt") => Some("minecraft:grass_block"),
            ("exdeorum:mycelium_spores", "minecraft:dirt") => Some("minecraft:mycelium"),
            ("exdeorum:warped_nylium_spores", "minecraft:netherrack") => {
                Some("minecraft:warped_nylium")
            }
            ("exdeorum:crimson_nylium_spores", "minecraft:netherrack") => {
                Some("minecraft:crimson_nylium")
            }
            _ => None,
        };
        if let Some(new_bid) = transform
            && let Some(bk) = sh.block_key(new_bid)
            && let Some(new_state) = sh.block_state_default(bk)
        {
            let _ = level.set_block(sh, pos, new_state, BlockUpdateFlags::CLIENTS);
            if let Some(slot) = player.selected_slot(sh) {
                let _ = player.set_inventory_slot(sh, slot as u32, held.shrink(1));
            }
            level.play_sound(
                sh,
                "minecraft:item.bone_meal.use",
                at,
                SoundSource::Blocks,
                0.8,
                1.0,
            );
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }

        // 3. Watering cans: refill from water/barrel, or water & accelerate crops in radius.
        if let Some(cap) = watering_can_capacity(&hid) {
            let is_infinite = cap == u32::MAX;
            let is_water_source = bid == "minecraft:water";
            if is_water_source {
                if !is_infinite
                    && let Some(slot) = player.selected_slot(sh)
                {
                    let mut filled = held;
                    filled.set_damage(0);
                    let _ = player.set_inventory_slot(sh, slot as u32, Some(filled));
                }
                level.play_sound(sh, "minecraft:item.bucket.fill", at, SoundSource::Blocks, 0.8, 1.2);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }

            if !is_infinite && held.damage() >= cap {
                level.play_sound(sh, "minecraft:block.note_block.bass", at, SoundSource::Blocks, 0.5, 0.8);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }

            let radius = watering_can_radius(&hid);
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    let p = [pos[0] + dx, pos[1], pos[2] + dz];
                    level.level_event(sh, 2011, p, 8);
                    // Also nudge crop/sapling block above or at `p` by setting moisture or ticking.
                    for check_y in [pos[1], pos[1] + 1] {
                        let cp = [pos[0] + dx, check_y, pos[2] + dz];
                        if let Some(blk) = level.block(sh, cp) {
                            let cbid = blk.id(sh);
                            if cbid == "minecraft:farmland" {
                                if let Some(nst) =
                                    sh.block_state_id("minecraft:farmland[moisture=7]")
                                {
                                    let _ =
                                        level.set_block(sh, cp, nst, BlockUpdateFlags::CLIENTS);
                                }
                            } else if matches!(
                                cbid.as_str(),
                                "minecraft:wheat"
                                    | "minecraft:carrots"
                                    | "minecraft:potatoes"
                                    | "minecraft:beetroots"
                            ) && let Some(st) = level.block_state(sh, cp)
                            {
                                let max_age = if cbid == "minecraft:beetroots" { 3 } else { 7 };
                                let age = (0..=max_age)
                                    .find(|a| {
                                        sh.block_state_id(&format!("{cbid}[age={a}]")) == Some(st)
                                    })
                                    .unwrap_or(0);
                                if age < max_age {
                                    let spec = format!("{cbid}[age={}]", age + 1);
                                    if let Some(nst) = sh.block_state_id(&spec) {
                                        let _ = level.set_block(
                                            sh,
                                            cp,
                                            nst,
                                            BlockUpdateFlags::CLIENTS,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if !is_infinite
                && player.game_mode(sh) != Some(mod_api::GameMode::Creative)
                && let Some(slot) = player.selected_slot(sh)
            {
                let mut worn = held;
                worn.set_damage((worn.damage() + 1).min(cap));
                let _ = player.set_inventory_slot(sh, slot as u32, Some(worn));
            }
            level.play_sound(sh, "minecraft:weather.rain", at, SoundSource::Blocks, 0.5, 1.3);
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }

        Flow::Continue
    }

    fn right_click_item(&self, host: HostSide<'_>, event: &mut RightClickItemEvent<'_>) -> Flow {
        let HostSide::Server(sh) = host else {
            return Flow::Continue;
        };
        let held = event.click.stack.clone();
        let hid = held.item().id(sh);
        if hid != "exdeorum:porcelain_bucket" && hid != "minecraft:bucket" {
            return Flow::Continue;
        }
        let Some(player) = sh.player(event.click.player) else {
            return Flow::Continue;
        };
        let Some(level) = player.level(sh) else {
            return Flow::Continue;
        };
        let Some((pos, bid)) = raycast_fluid_source(sh, level, player, &hid) else {
            return Flow::Continue;
        };
        if try_pickup_world_fluid(sh, level, player, event.click.hand, &held, &hid, pos, &bid) {
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn entity_tick_listened(
        &self,
        _host: &mut dyn ServerHost,
        event: &mut EntityTickListenedEvent,
    ) {
        event.listened = true;
    }

    fn entity_tick_post(&self, host: &mut dyn ServerHost, event: &mut EntityTickPostEvent<'_>) {
        let Some(level) = host.level(event.dimension) else {
            return;
        };
        let Some(ent) = host.entity(event.entity) else {
            return;
        };
        let Some(pos_f) = ent.position(host) else {
            return;
        };
        let block_pos = [
            pos_f[0].floor() as i32,
            pos_f[1].floor() as i32,
            pos_f[2].floor() as i32,
        ];
        let Some(blk) = level.block(host, block_pos) else {
            return;
        };
        if blk.id(host) != "exdeorum:witch_water" {
            return;
        }

        let kind = event.kind;
        // Player effects matching Ex Deorum: Blindness + Slowness while immersed in witch water.
        if kind == "minecraft:player" {
            let game_time = level.game_time(host).unwrap_or(0);
            if game_time % 20 == 0
                && let Some(living) = host.living(ent)
            {
                for eff_id in ["minecraft:blindness", "minecraft:slowness"] {
                    if let Some(ek) = host.effect_key(eff_id) {
                        let eff = ActiveEffect::new(ek, 120, 0, false, true, true);
                        let _ = living.add_effect(host, &eff);
                    }
                }
            }
            return;
        }

        // Classic Ex Deorum mob transformations inside witch water.
        let (target_kind, extra_nbt): (&str, Option<(&str, Tag)>) = match kind {
            "minecraft:squid" | "minecraft:glow_squid" => ("minecraft:ghast", None),
            "minecraft:skeleton" => ("minecraft:wither_skeleton", None),
            "minecraft:creeper" => ("minecraft:creeper", Some(("powered", Tag::Byte(1)))),
            "minecraft:villager" => ("minecraft:witch", None),
            "minecraft:spider" => ("minecraft:cave_spider", None),
            "minecraft:pig" => ("minecraft:zombified_piglin", None),
            "minecraft:cow" => ("minecraft:mooshroom", None),
            "minecraft:slime" => ("minecraft:magma_cube", None),
            "minecraft:rabbit" => ("minecraft:rabbit", Some(("RabbitType", Tag::Int(99)))),
            _ => return,
        };

        // Avoid re-converting an already-powered creeper or killer rabbit every tick.
        if kind == target_kind
            && let Some((k, ref expected)) = extra_nbt
            && let Some(nbt) = ent.nbt(host)
            && nbt.get(&k.into()) == Some(expected)
        {
            return;
        }

        let mut summon_nbt = Compound::new();
        if let Some((k, v)) = extra_nbt {
            summon_nbt.insert(k.into(), v);
        }
        let dim = event.dimension.to_owned();
        if host.summon(&dim, target_kind, pos_f, summon_nbt).is_some() {
            let _ = ent.discard(host);
            level.play_sound(
                host,
                "minecraft:entity.witch.celebrate",
                pos_f,
                SoundSource::Hostile,
                0.7,
                0.9,
            );
            level.level_event(host, 2003, block_pos, 0);
        }
    }

    fn register_configs(&self, _host: HostSide, event: &mut RegisterConfigsEvent<'_>) {
        event
            .configs
            .push(Config::new("exdeorum", ConfigKind::Server, DEFAULT_CONFIG_TOML));
    }

    fn config_loading(&self, _host: HostSide, event: &mut ConfigLoadingEvent<'_>) {
        if event.config.mod_id == "exdeorum" {
            apply_config_text(&event.config.text);
        }
    }

    fn config_reloading(&self, _host: HostSide, event: &mut ConfigReloadingEvent<'_>) {
        if event.config.mod_id == "exdeorum" {
            apply_config_text(&event.config.text);
        }
    }
}
