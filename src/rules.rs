//! Pure, deterministic simulation rules translated 1:1 from Ex Deorum 5.1 (`GPL-3.0-only`).
//!
//! References in decompiled source:
//! - `SieveLogic.java`: `SIEVE_INTERVAL = 0.1f`, `COMPRESSED_SIEVE_INTERVAL = 0.075f`,
//!   mechanical interval `0.01f`, efficiency bonus `+0.17f/level`, fortune bonus `0.3f` reroll.
//! - `BarrelBlockEntity.java`: `MAX_CAPACITY = 1000`, `barrelProgressStep = 0.004`,
//!   fluid transform duration `1700` ticks (`witch_water`), burning `300` ticks.
//! - `AbstractCrucibleBlockEntity.java`: `MAX_SOLIDS = 1000`, `MAX_FLUID_CAPACITY = 4000`,
//!   water crucible melt rate `4`, lava crucible melt rate = heat source value below.
//! - `InfestedLeavesBlockEntity.java`: `MAX_PROGRESS = 16000`, `SPREAD_THRESHOLD = 9600`,
//!   `PROGRESS_INTERVAL = 80`, `SPREAD_INTERVAL = 40`.
//! - `MechanicalHammerBlockEntity.java`: `TOTAL_PROGRESS = 10_000_000`, `PROGRESS_INTERVAL = 50_000`,
//!   `40_000` FE buffer, `20` FE/t.
//! - `MechanicalSieveBlockEntity.java`: `40_000` FE buffer, `40` FE/t, `22` slots (`0` in, `1` mesh, `2..22` out).

use crate::recipe_data::{
    AmountSpec, BARREL_COMPOST_RECIPES, BARREL_FLUID_MIXING_RECIPES, BARREL_MIXING_RECIPES,
    COMPRESSED_HAMMER_RECIPES, COMPRESSED_SIEVE_RECIPES, CROOK_RECIPES, FLUID_TRANSFORM_RECIPES,
    HAMMER_RECIPES, HEAT_SOURCE_RECIPES, LAVA_CRUCIBLE_RECIPES, SIEVE_RECIPES,
    WATER_CRUCIBLE_RECIPES,
};

// Exact constants from decompiled Java source:
pub const SIEVE_INTERVAL: f32 = 0.1;
pub const COMPRESSED_SIEVE_INTERVAL: f32 = 0.075;
pub const MECHANICAL_SIEVE_INTERVAL: f32 = 0.01;
pub const EFFICIENCY_PER_LEVEL: f32 = 0.17;
pub const FORTUNE_REROLL_CHANCE: f32 = 0.3;

pub const BARREL_MAX_CAPACITY: u16 = 1000;
pub const BARREL_WATER_BOTTLE_MB: u16 = 250;
pub const BARREL_BURN_TICKS: f32 = 300.0;
pub const BARREL_FLUID_BOTTOM: f32 = 0.0625;
pub const BARREL_FLUID_TOP: f32 = 0.875;

pub const CRUCIBLE_MAX_SOLIDS: u16 = 1000;
pub const CRUCIBLE_MAX_FLUID: u16 = 4000;
pub const WATER_CRUCIBLE_MELT_RATE: u16 = 4;
pub const CRUCIBLE_FLUID_BOTTOM: f32 = 0.25;
pub const CRUCIBLE_FLUID_TOP: f32 = 0.875;

pub const INFESTED_MAX_PROGRESS: u16 = 16_000;
pub const INFESTED_SPREAD_THRESHOLD: u16 = 9_600;
pub const INFESTED_PROGRESS_INTERVAL: u16 = 80;
pub const INFESTED_SPREAD_INTERVAL: u16 = 40;

pub const MECH_HAMMER_TOTAL_PROGRESS: i32 = 10_000_000;
pub const MECH_HAMMER_PROGRESS_INTERVAL: i32 = 50_000;
pub const MECH_HAMMER_SLOTS: usize = 3;
pub const MECH_SIEVE_SLOTS: usize = 22;

pub const FLUID_EMPTY: u8 = 0;
pub const FLUID_WATER: u8 = 1;
pub const FLUID_LAVA: u8 = 2;
pub const FLUID_WITCH_WATER: u8 = 3;

pub const REDSTONE_IGNORE: u8 = 0;
pub const REDSTONE_UNPOWERED: u8 = 1;
pub const REDSTONE_POWERED: u8 = 2;

pub fn fluid_id_to_code(id: &str) -> u8 {
    match id {
        "minecraft:water" => FLUID_WATER,
        "minecraft:lava" => FLUID_LAVA,
        "exdeorum:witch_water" => FLUID_WITCH_WATER,
        _ => FLUID_EMPTY,
    }
}

pub fn fluid_code_to_id(code: u8) -> &'static str {
    match code {
        FLUID_WATER => "minecraft:water",
        FLUID_LAVA => "minecraft:lava",
        FLUID_WITCH_WATER => "exdeorum:witch_water",
        _ => "",
    }
}

/// Deterministic SplitMix64 PRNG (safe on WASM/Android/iOS, zero OS entropy deps).
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    pub fn next_range_u32(&mut self, bound: u32) -> u32 {
        if bound <= 1 {
            0
        } else {
            (self.next_u64() % bound as u64) as u32
        }
    }
}

/// Rolls string drops from breaking `exdeorum:infested_leaves`.
///
/// Below half infestation (`progress < INFESTED_MAX_PROGRESS / 2`), drops `0`.
/// At or above half infestation:
/// - Wooden/other crook: 80% chance of `1` string (~32 per 40-leaf tree).
/// - Bone crook: 80% chance of `1` string + 25% chance of `+1` (~42 per 40-leaf tree).
/// - Hand/other tool: 50% chance of `1` string (~20 per 40-leaf tree).
pub fn roll_infested_leaves_string(
    progress: u16,
    is_crook: bool,
    is_bone_crook: bool,
    rng: &mut Rng,
) -> u32 {
    if progress < INFESTED_MAX_PROGRESS / 2 {
        return 0;
    }
    if is_crook {
        let base = u32::from(rng.next_f32() < 0.80);
        let bonus = u32::from(is_bone_crook && rng.next_f32() < 0.25);
        base + bonus
    } else {
        u32::from(rng.next_f32() < 0.50)
    }
}

pub fn roll_amount(spec: AmountSpec, rng: &mut Rng) -> u32 {
    match spec {
        AmountSpec::Const(v) => v.max(0.0).round() as u32,
        AmountSpec::Binomial { n, p } => {
            let trials = n.max(0.0).round() as u32;
            let prob = p.clamp(0.0, 1.0);
            let mut hits = 0u32;
            for _ in 0..trials {
                if rng.next_f32() < prob {
                    hits += 1;
                }
            }
            hits
        }
        AmountSpec::Uniform { min, max } => {
            let lo = min.round().max(0.0) as u32;
            let hi = max.round().max(lo as f32) as u32;
            lo + rng.next_range_u32(hi - lo + 1)
        }
    }
}

// ---------------------------------------------------------------------------
// Recipe lookups
// ---------------------------------------------------------------------------

pub fn has_sieve_recipes(mesh: &str, input: &str, compressed: bool) -> bool {
    let table = if compressed {
        COMPRESSED_SIEVE_RECIPES
    } else {
        SIEVE_RECIPES
    };
    table.iter().any(|r| r.mesh == mesh && r.input == input)
}

pub fn roll_sieve_drops(
    mesh: &str,
    input: &str,
    compressed: bool,
    fortune: u32,
    limit_moss: bool,
    rng: &mut Rng,
) -> Vec<(&'static str, u32)> {
    let table = if compressed {
        COMPRESSED_SIEVE_RECIPES
    } else {
        SIEVE_RECIPES
    };
    let is_moss = input == "minecraft:moss_block" || input == "exdeorum:compressed_moss_block";
    let mut drops = Vec::new();
    for recipe in table.iter().filter(|r| r.mesh == mesh && r.input == input) {
        let mut amount = roll_amount(recipe.amount, rng);
        for _ in 0..fortune {
            if rng.next_f32() < FORTUNE_REROLL_CHANCE {
                amount += roll_amount(recipe.amount, rng);
            }
        }
        if amount > 0 {
            drops.push((recipe.result, amount));
            if limit_moss && is_moss && rng.next_range_u32(5) != 0 && drops.len() >= 2 {
                break;
            }
        }
    }
    drops
}

pub fn find_compost_volume(item_id: &str) -> Option<u16> {
    BARREL_COMPOST_RECIPES
        .iter()
        .find(|r| r.input == item_id)
        .map(|r| r.volume)
}

pub fn find_barrel_mixing(fluid_id: &str, fluid_amount: u16, item_id: &str) -> Option<(u16, &'static str)> {
    BARREL_MIXING_RECIPES
        .iter()
        .find(|r| r.fluid == fluid_id && fluid_amount >= r.fluid_amount && r.input == item_id)
        .map(|r| (r.fluid_amount, r.result))
}

pub fn find_barrel_fluid_mixing(
    base_fluid_id: &str,
    base_amount: u16,
    additive_fluid_id: &str,
) -> Option<(u16, bool, &'static str)> {
    BARREL_FLUID_MIXING_RECIPES
        .iter()
        .find(|r| {
            r.base_fluid == base_fluid_id
                && base_amount >= r.base_amount
                && r.additive_fluid == additive_fluid_id
        })
        .map(|r| (r.base_amount, r.consumes_additive, r.result))
}

pub type FluidTransformMatch = (u32, u32, &'static str, &'static [(&'static str, u32)]);

pub fn find_fluid_transform(
    base_fluid_id: &str,
    catalyst_block: &str,
) -> Option<FluidTransformMatch> {
    FLUID_TRANSFORM_RECIPES
        .iter()
        .find(|r| r.base_fluid == base_fluid_id && r.catalyst_block == catalyst_block)
        .map(|r| (r.duration_ticks, r.result_color, r.result_fluid, r.byproducts))
}

pub fn find_water_crucible(item_id: &str) -> Option<u16> {
    WATER_CRUCIBLE_RECIPES
        .iter()
        .find(|r| r.input == item_id)
        .map(|r| r.amount)
}

pub fn find_lava_crucible(item_id: &str) -> Option<u16> {
    LAVA_CRUCIBLE_RECIPES
        .iter()
        .find(|r| r.input == item_id)
        .map(|r| r.amount)
}

pub fn find_heat_source(block_id: &str) -> u16 {
    HEAT_SOURCE_RECIPES
        .iter()
        .find(|r| r.block == block_id)
        .map(|r| r.heat)
        .unwrap_or(0)
}

pub fn find_hammer_recipe(block_id: &str) -> Option<(&'static str, AmountSpec)> {
    HAMMER_RECIPES
        .iter()
        .find(|r| r.input == block_id)
        .map(|r| (r.result, r.amount))
}

pub fn find_compressed_hammer_recipe(block_id: &str) -> Option<(&'static str, AmountSpec)> {
    COMPRESSED_HAMMER_RECIPES
        .iter()
        .find(|r| r.input == block_id)
        .map(|r| (r.result, r.amount))
}

pub fn find_crook_drops(block_id: &str) -> Vec<(f32, &'static str)> {
    CROOK_RECIPES
        .iter()
        .filter(|r| r.block == block_id)
        .map(|r| (r.chance, r.result))
        .collect()
}

/// Deterministic compost color blend matching `BarrelBlockEntity.addCompost`.
pub fn compost_color_for_item(item_id: &str) -> (u8, u8, u8) {
    if item_id.contains("leaves") || item_id.contains("sapling") || item_id.contains("grass") || item_id.contains("moss") || item_id.contains("vine") || item_id.contains("seed") || item_id.contains("kelp") || item_id.contains("cactus") {
        (78, 122, 46)
    } else if item_id.contains("apple") || item_id.contains("berry") || item_id.contains("poppy") || item_id.contains("red") || item_id.contains("beef") || item_id.contains("pork") {
        (160, 62, 52)
    } else if item_id.contains("wheat") || item_id.contains("bread") || item_id.contains("dandelion") || item_id.contains("pumpkin") || item_id.contains("carrot") {
        (182, 136, 52)
    } else if item_id.contains("mushroom") || item_id.contains("potato") || item_id.contains("string") || item_id.contains("rotten") {
        (124, 98, 72)
    } else {
        (106, 86, 58)
    }
}

pub fn blend_compost_color(
    old_compost: u16,
    new_compost: u16,
    old_rgb: (u8, u8, u8),
    item_rgb: (u8, u8, u8),
) -> (u8, u8, u8) {
    if new_compost == 0 {
        return (0, 0, 0);
    }
    let w_new = (new_compost.saturating_sub(old_compost)) as f32 / new_compost as f32;
    let w_old = 1.0 - w_new;
    (
        (w_new * item_rgb.0 as f32 + w_old * old_rgb.0 as f32).round().clamp(0.0, 255.0) as u8,
        (w_new * item_rgb.1 as f32 + w_old * old_rgb.1 as f32).round().clamp(0.0, 255.0) as u8,
        (w_new * item_rgb.2 as f32 + w_old * old_rgb.2 as f32).round().clamp(0.0, 255.0) as u8,
    )
}

/// Parses an enchantment level from Horizon's debug NBT string (e.g. `minecraft:efficiency`).
pub fn parse_enchant_level_from_debug(debug: &str, enchant_id: &str) -> u32 {
    if let Some(pos) = debug.find(enchant_id) {
        let rest = &debug[pos + enchant_id.len()..];
        let mut digits = String::new();
        for ch in rest.chars().take(16) {
            if ch.is_ascii_digit() {
                digits.push(ch);
            } else if !digits.is_empty() {
                break;
            }
        }
        if let Ok(lvl) = digits.parse::<u32>() {
            return lvl.min(10);
        }
    }
    0
}

/// Advance crucible melting by one tick; returns `(new_solids, new_fluid_amount)`.
pub fn step_crucible_melt(solids: u16, fluid_amount: u16, rate: u16) -> (u16, u16) {
    if solids == 0 || rate == 0 || fluid_amount >= CRUCIBLE_MAX_FLUID {
        return (solids, fluid_amount);
    }
    let room = CRUCIBLE_MAX_FLUID - fluid_amount;
    let melt = rate.min(solids).min(room);
    (solids - melt, fluid_amount + melt)
}

/// Advance redstone check helper.
pub fn redstone_allows(mode: u8, powered: bool) -> bool {
    match mode {
        REDSTONE_UNPOWERED => !powered,
        REDSTONE_POWERED => powered,
        _ => true,
    }
}

/// Computes visual height fraction `0.0..=1.0` for barrel fluid/compost rendering.
pub fn barrel_fill_y_top(amount: u16) -> f32 {
    let frac = (amount.min(BARREL_MAX_CAPACITY) as f32) / (BARREL_MAX_CAPACITY as f32);
    BARREL_FLUID_BOTTOM + frac * (BARREL_FLUID_TOP - BARREL_FLUID_BOTTOM)
}

/// Computes visual height fraction `0.25..=0.875` for crucible fluid/solid rendering.
pub fn crucible_fill_y_top(amount: u16, max: u16) -> f32 {
    let frac = (amount.min(max) as f32) / (max.max(1) as f32);
    CRUCIBLE_FLUID_BOTTOM + frac * (CRUCIBLE_FLUID_TOP - CRUCIBLE_FLUID_BOTTOM)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_small_seed_well_distributed() {
        // Small spawn coordinate seed (4615) must not get stuck near 0.0.
        let sample = Rng::new(4615).next_f32();
        assert!(
            sample > 0.05 && sample < 0.95,
            "expected well-distributed first roll for seed 4615, got {sample}"
        );

        let mut high = 0usize;
        let mut low = 0usize;
        for seed in 0..1000u64 {
            let v = Rng::new(seed).next_f32();
            assert!((0.0..1.0).contains(&v));
            if v >= 0.5 {
                high += 1;
            } else {
                low += 1;
            }
        }
        assert!(
            high > 400 && low > 400,
            "expected balanced first rolls across seeds 0..1000, got low={low}, high={high}"
        );
    }

    #[test]
    fn infested_leaves_string_drops_scaled_by_progress() {
        // Below half progress drops 0 string regardless of tool.
        for seed in 0..100u64 {
            let mut rng = Rng::new(seed);
            assert_eq!(roll_infested_leaves_string(0, true, true, &mut rng), 0);
            assert_eq!(
                roll_infested_leaves_string(INFESTED_MAX_PROGRESS / 2 - 1, true, false, &mut rng),
                0
            );
        }

        // Across 1000 fully infested leaves, averages stay realistic (~0.8 crook, ~1.05 bone, ~0.5 hand).
        let n = 1000u64;
        let hand: u32 = (0..n)
            .map(|s| roll_infested_leaves_string(INFESTED_MAX_PROGRESS, false, false, &mut Rng::new(s)))
            .sum();
        let crook: u32 = (0..n)
            .map(|s| roll_infested_leaves_string(INFESTED_MAX_PROGRESS, true, false, &mut Rng::new(s)))
            .sum();
        let bone: u32 = (0..n)
            .map(|s| roll_infested_leaves_string(INFESTED_MAX_PROGRESS, true, true, &mut Rng::new(s)))
            .sum();
        assert!((400..=600).contains(&hand), "hand={hand}");
        assert!((700..=900).contains(&crook), "crook={crook}");
        assert!((920..=1180).contains(&bone), "bone={bone}");
    }
}
