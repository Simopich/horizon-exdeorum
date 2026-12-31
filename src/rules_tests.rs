//! Unit tests verifying Ex Deorum 5.1 parity rules, recipes, and config bounds.

use crate::catalog::{
    BLOCK_PATHS, NON_BLOCK_ITEM_PATHS, is_barrel_path, is_compressed_hammer_id,
    is_compressed_sieve_path, is_crook_id, is_hammer_id, is_lava_crucible_path, is_mesh_id,
    is_sieve_path, is_water_crucible_path,
};
use crate::config::{DEFAULT_CONFIG_TOML, GameplayConfig};
use crate::recipe_data::{
    AmountSpec, BARREL_COMPOST_RECIPES, COMPRESSED_HAMMER_RECIPES, COMPRESSED_SIEVE_RECIPES,
    HAMMER_RECIPES, SIEVE_RECIPES,
};
use crate::rules::{
    CRUCIBLE_MAX_FLUID, REDSTONE_IGNORE, REDSTONE_POWERED, REDSTONE_UNPOWERED, Rng,
    barrel_fill_y_top, blend_compost_color, compost_color_for_item, crucible_fill_y_top,
    find_barrel_fluid_mixing, find_barrel_mixing, find_compost_volume, find_compressed_hammer_recipe,
    find_crook_drops, find_fluid_transform, find_hammer_recipe, find_heat_source,
    find_lava_crucible, find_water_crucible, has_sieve_recipes, parse_enchant_level_from_debug,
    redstone_allows, roll_amount, roll_sieve_drops, step_crucible_melt,
};

#[test]
fn catalog_contains_expected_vanilla_and_core_counts() {
    assert_eq!(BLOCK_PATHS.len(), 80);
    assert_eq!(NON_BLOCK_ITEM_PATHS.len(), 73);
    assert!(BLOCK_PATHS.iter().any(|p| is_sieve_path(p)));
    assert!(BLOCK_PATHS.iter().any(|p| is_compressed_sieve_path(p)));
    assert!(BLOCK_PATHS.iter().any(|p| is_barrel_path(p)));
    assert!(BLOCK_PATHS.iter().any(|p| is_water_crucible_path(p)));
    assert!(BLOCK_PATHS.iter().any(|p| is_lava_crucible_path(p)));
    assert!(is_mesh_id("exdeorum:string_mesh"));
    assert!(is_hammer_id("exdeorum:stone_hammer"));
    assert!(is_compressed_hammer_id("exdeorum:compressed_diamond_hammer"));
    assert!(is_crook_id("exdeorum:crook"));
}

#[test]
fn sieve_recipes_loaded_and_roll_drops() {
    assert!(SIEVE_RECIPES.len() >= 600);
    assert!(COMPRESSED_SIEVE_RECIPES.len() >= 600);
    assert!(has_sieve_recipes("exdeorum:string_mesh", "minecraft:dirt", false));
    assert!(has_sieve_recipes("exdeorum:diamond_mesh", "exdeorum:crushed_blackstone", false));
    assert!(has_sieve_recipes(
        "exdeorum:diamond_mesh",
        "exdeorum:compressed_crushed_blackstone",
        true
    ));
    let mut rng = Rng::new(42);
    let drops = roll_sieve_drops("exdeorum:string_mesh", "minecraft:dirt", false, 0, true, &mut rng);
    assert!(!drops.is_empty());
}

#[test]
fn barrel_compost_mixing_and_witch_water_transform() {
    assert!(BARREL_COMPOST_RECIPES.len() >= 50);
    assert_eq!(find_compost_volume("minecraft:apple"), Some(100));
    assert_eq!(
        find_barrel_mixing("minecraft:water", 1000, "exdeorum:dust"),
        Some((1000, "minecraft:clay"))
    );
    assert_eq!(
        find_barrel_fluid_mixing("minecraft:lava", 1000, "exdeorum:witch_water"),
        Some((1000, true, "minecraft:blackstone"))
    );
    let (dur, color, res, byps) =
        find_fluid_transform("minecraft:water", "minecraft:mycelium").expect("witch water transform");
    assert_eq!(dur, 1700);
    assert_eq!(res, "exdeorum:witch_water");
    assert!(color != 0);
    assert!(!byps.is_empty());

    let c1 = compost_color_for_item("minecraft:oak_leaves");
    let c2 = blend_compost_color(0, 100, (0, 0, 0), c1);
    assert_eq!(c2, c1);
}

#[test]
fn crucible_melting_and_heat_sources() {
    assert!(find_water_crucible("minecraft:apple").is_some());
    assert_eq!(find_lava_crucible("minecraft:cobblestone"), Some(250));
    assert!(find_heat_source("minecraft:fire") > 0);
    let (s, f) = step_crucible_melt(250, 0, 5);
    assert_eq!((s, f), (245, 5));
    let (s2, f2) = step_crucible_melt(10, CRUCIBLE_MAX_FLUID - 4, 20);
    assert_eq!((s2, f2), (6, CRUCIBLE_MAX_FLUID));
}

#[test]
fn hammers_compressed_hammers_and_crooks() {
    assert!(HAMMER_RECIPES.len() >= 20);
    assert!(COMPRESSED_HAMMER_RECIPES.len() >= 8);
    let (res, amt) = find_hammer_recipe("minecraft:cobblestone").expect("cobble hammer");
    assert_eq!(res, "minecraft:gravel");
    assert_eq!(amt, AmountSpec::Const(1.0));
    let (cres, camt) =
        find_compressed_hammer_recipe("exdeorum:compressed_cobblestone").expect("compressed cobble");
    assert_eq!(cres, "minecraft:gravel");
    assert_eq!(camt, AmountSpec::Const(9.0));
    assert!(!find_crook_drops("minecraft:oak_leaves").is_empty());
}

#[test]
fn rng_redstone_enchant_and_geometry_helpers() {
    let mut rng = Rng::new(7);
    let v = roll_amount(AmountSpec::Uniform { min: 2.0, max: 5.0 }, &mut rng);
    assert!((2..=5).contains(&v));
    assert!(redstone_allows(REDSTONE_IGNORE, true));
    assert!(redstone_allows(REDSTONE_UNPOWERED, false));
    assert!(!redstone_allows(REDSTONE_UNPOWERED, true));
    assert!(redstone_allows(REDSTONE_POWERED, true));
    assert!(!redstone_allows(REDSTONE_POWERED, false));
    assert_eq!(
        parse_enchant_level_from_debug("{minecraft:efficiency: 3}", "minecraft:efficiency"),
        3
    );
    assert!(barrel_fill_y_top(0) < barrel_fill_y_top(1000));
    assert!(crucible_fill_y_top(0, 4000) < crucible_fill_y_top(4000, 4000));
}

#[test]
fn config_parsing_and_bounds_clamping() {
    let def = GameplayConfig::parse(DEFAULT_CONFIG_TOML);
    assert_eq!(def.simultaneous_sieve_range, 2);
    assert_eq!(def.mechanical_sieve_energy_storage, 40_000);
    assert_eq!(def.mechanical_hammer_energy_consumption, 20);
    let bad = GameplayConfig::parse("simultaneous_sieve_range = 999\nbarrel_progress_step = -5.0\nsieve_interval = 99999\n");
    assert_eq!(bad.simultaneous_sieve_range, 6);
    assert_eq!(bad.barrel_progress_step, 0.0);
    assert_eq!(bad.sieve_interval, 200);
}

#[test]
fn fluid_pickup_mapping_and_look_direction() {
    use crate::{FluidPickup, look_direction, match_fluid_pickup};

    // Porcelain bucket picks up water, lava, and witch water source blocks.
    assert_eq!(
        match_fluid_pickup("exdeorum:porcelain_bucket", "minecraft:water", None),
        Some(FluidPickup {
            filled_item: "exdeorum:porcelain_water_bucket",
            sound: "minecraft:item.bucket.fill",
        })
    );
    assert_eq!(
        match_fluid_pickup("exdeorum:porcelain_bucket", "minecraft:water", Some("0")),
        Some(FluidPickup {
            filled_item: "exdeorum:porcelain_water_bucket",
            sound: "minecraft:item.bucket.fill",
        })
    );
    assert_eq!(
        match_fluid_pickup("exdeorum:porcelain_bucket", "minecraft:lava", Some("0")),
        Some(FluidPickup {
            filled_item: "exdeorum:porcelain_lava_bucket",
            sound: "minecraft:item.bucket.fill_lava",
        })
    );
    assert_eq!(
        match_fluid_pickup("exdeorum:porcelain_bucket", "exdeorum:witch_water", None),
        Some(FluidPickup {
            filled_item: "exdeorum:porcelain_witch_water_bucket",
            sound: "minecraft:item.bucket.fill",
        })
    );

    // Vanilla bucket picks up witch water source blocks (water/lava left to vanilla).
    assert_eq!(
        match_fluid_pickup("minecraft:bucket", "exdeorum:witch_water", Some("0")),
        Some(FluidPickup {
            filled_item: "exdeorum:witch_water_bucket",
            sound: "minecraft:item.bucket.fill",
        })
    );
    assert_eq!(match_fluid_pickup("minecraft:bucket", "minecraft:water", Some("0")), None);
    assert_eq!(match_fluid_pickup("minecraft:bucket", "minecraft:lava", Some("0")), None);

    // Flowing fluids (level != "0") must be rejected.
    for lvl in ["1", "2", "7", "8", "15"] {
        assert_eq!(
            match_fluid_pickup("exdeorum:porcelain_bucket", "minecraft:water", Some(lvl)),
            None
        );
        assert_eq!(
            match_fluid_pickup("exdeorum:porcelain_bucket", "minecraft:lava", Some(lvl)),
            None
        );
        assert_eq!(
            match_fluid_pickup("exdeorum:porcelain_bucket", "exdeorum:witch_water", Some(lvl)),
            None
        );
        assert_eq!(
            match_fluid_pickup("minecraft:bucket", "exdeorum:witch_water", Some(lvl)),
            None
        );
    }

    // Non-bucket items and non-fluid blocks are rejected.
    assert_eq!(match_fluid_pickup("minecraft:stick", "minecraft:water", Some("0")), None);
    assert_eq!(match_fluid_pickup("exdeorum:porcelain_bucket", "minecraft:stone", None), None);

    // Look direction matches Minecraft yaw/pitch conventions.
    let south = look_direction(0.0, 0.0);
    assert!((south[0]).abs() < 1e-6 && (south[1]).abs() < 1e-6 && (south[2] - 1.0).abs() < 1e-6);
    let west = look_direction(90.0, 0.0);
    assert!((west[0] + 1.0).abs() < 1e-6 && (west[1]).abs() < 1e-6 && (west[2]).abs() < 1e-6);
    let down = look_direction(0.0, 90.0);
    assert!((down[0]).abs() < 1e-6 && (down[1] + 1.0).abs() < 1e-6 && (down[2]).abs() < 1e-6);
}
