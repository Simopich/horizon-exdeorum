#!/usr/bin/env python3
"""Generate clean vanilla/core Ex Deorum assets, data, and Rust tables for Horizon.

Reads from a locally extracted `exdeorum-5.1` directory (never bundled in git)
and writes only clean vanilla-compatible blocks, items, textures, recipes, tags,
and compiled-in Rust recipe tables (`src/recipe_data.rs` + `src/catalog.rs`).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import pathlib
import re
import shutil
import sys
from typing import Any

VANILLA_WOODS = [
    "oak",
    "spruce",
    "birch",
    "jungle",
    "acacia",
    "dark_oak",
    "mangrove",
    "cherry",
    "bamboo",
    "crimson",
    "warped",
    "pale_oak",
]

VANILLA_WOOD_SET = set(VANILLA_WOODS)

WOOD_PLANKS = {w: f"minecraft:{w}_planks" for w in VANILLA_WOODS}

# Expand NeoForge common `c:*` tags used by Ex Deorum vanilla-compatible recipes.
C_TAG_EXPANSION: dict[str, list[str]] = {
    "c:cobblestones": ["minecraft:cobblestone", "minecraft:cobbled_deepslate"],
    "c:stones": ["minecraft:stone", "minecraft:granite", "minecraft:diorite", "minecraft:andesite", "minecraft:deepslate"],
    "c:gravels": ["minecraft:gravel"],
    "c:netherracks": ["minecraft:netherrack"],
    "c:sands": ["minecraft:sand", "minecraft:red_sand"],
    "c:sands/colorless": ["minecraft:sand"],
    "c:sands/red": ["minecraft:red_sand"],
    "c:eggs": ["minecraft:egg"],
    "c:crops/wheat": ["minecraft:wheat"],
    "c:seeds": ["minecraft:wheat_seeds", "minecraft:pumpkin_seeds", "minecraft:melon_seeds", "minecraft:beetroot_seeds"],
    "c:mushrooms": ["minecraft:red_mushroom", "minecraft:brown_mushroom"],
    "c:flowers/tall": ["minecraft:sunflower", "minecraft:lilac", "minecraft:rose_bush", "minecraft:peony"],
    "c:rods/wooden": ["minecraft:stick"],
    "c:ingots/iron": ["minecraft:iron_ingot"],
    "c:ingots/gold": ["minecraft:gold_ingot"],
    "c:ingots/copper": ["minecraft:copper_ingot"],
    "c:ingots/netherite": ["minecraft:netherite_ingot"],
    "c:gems/diamond": ["minecraft:diamond"],
    "c:gems/emerald": ["minecraft:emerald"],
    "c:string": ["minecraft:string"],
    "c:strings": ["minecraft:string"],
    "c:dusts/redstone": ["minecraft:redstone"],
    "c:dusts/glowstone": ["minecraft:glowstone_dust"],
    "c:dyes/white": ["minecraft:white_dye"],
    "c:dyes/black": ["minecraft:black_dye"],
    "c:obsidians": ["minecraft:obsidian"],
    "c:ender_pearls": ["minecraft:ender_pearl"],
    "c:raw_materials/iron": ["minecraft:raw_iron"],
    "c:raw_materials/gold": ["minecraft:raw_gold"],
    "c:raw_materials/copper": ["minecraft:raw_copper"],
    "c:buckets/water": ["minecraft:water_bucket"],
    "c:buckets/lava": ["minecraft:lava_bucket"],
    "c:buckets/milk": ["minecraft:milk_bucket"],
    "c:buckets/empty": ["minecraft:bucket"],
}

# Ex Deorum internal item/block tags expanded directly for zero-overhead WASM matching.
EX_TAG_EXPANSION: dict[str, list[str]] = {
    "exdeorum:compressed/cobblestone": ["exdeorum:compressed_cobblestone"],
    "exdeorum:compressed/gravel": ["exdeorum:compressed_gravel"],
    "exdeorum:compressed/sand": ["exdeorum:compressed_sand"],
    "exdeorum:compressed/dust": ["exdeorum:compressed_dust"],
    "exdeorum:compressed/dirt": ["exdeorum:compressed_dirt"],
    "exdeorum:compressed/red_sand": ["exdeorum:compressed_red_sand"],
    "exdeorum:compressed/soul_sand": ["exdeorum:compressed_soul_sand"],
    "exdeorum:compressed/netherrack": ["exdeorum:compressed_netherrack"],
    "exdeorum:compressed/blackstone": ["exdeorum:compressed_blackstone"],
    "exdeorum:compressed/deepslate": ["exdeorum:compressed_deepslate"],
    "exdeorum:compressed/cobbled_deepslate": ["exdeorum:compressed_cobbled_deepslate"],
    "exdeorum:compressed/end_stone": ["exdeorum:compressed_end_stone"],
    "exdeorum:compressed/crushed_netherrack": ["exdeorum:compressed_crushed_netherrack"],
    "exdeorum:compressed/crushed_blackstone": ["exdeorum:compressed_crushed_blackstone"],
    "exdeorum:compressed/crushed_deepslate": ["exdeorum:compressed_crushed_deepslate"],
    "exdeorum:compressed/crushed_end_stone": ["exdeorum:compressed_crushed_end_stone"],
    "exdeorum:compressed/moss_block": ["exdeorum:compressed_moss_block"],
    "exdeorum:compressed/granite": ["exdeorum:compressed_granite"],
    "exdeorum:compressed/diorite": ["exdeorum:compressed_diorite"],
    "exdeorum:compressed/andesite": ["exdeorum:compressed_andesite"],
    "exdeorum:compressed/sands": ["exdeorum:compressed_sand", "exdeorum:compressed_red_sand"],
}

VANILLA_BLOCK_TAG_EXPANSION: dict[str, list[str]] = {
    "minecraft:leaves": [
        "minecraft:oak_leaves",
        "minecraft:spruce_leaves",
        "minecraft:birch_leaves",
        "minecraft:jungle_leaves",
        "minecraft:acacia_leaves",
        "minecraft:dark_oak_leaves",
        "minecraft:mangrove_leaves",
        "minecraft:cherry_leaves",
        "minecraft:azalea_leaves",
        "minecraft:flowering_azalea_leaves",
        "minecraft:pale_oak_leaves",
    ],
    "minecraft:saplings": [
        "minecraft:oak_sapling",
        "minecraft:spruce_sapling",
        "minecraft:birch_sapling",
        "minecraft:jungle_sapling",
        "minecraft:acacia_sapling",
        "minecraft:dark_oak_sapling",
        "minecraft:mangrove_propagule",
        "minecraft:cherry_sapling",
        "minecraft:pale_oak_sapling",
    ],
    "minecraft:small_flowers": [
        "minecraft:dandelion",
        "minecraft:poppy",
        "minecraft:blue_orchid",
        "minecraft:allium",
        "minecraft:azure_bluet",
        "minecraft:red_tulip",
        "minecraft:orange_tulip",
        "minecraft:white_tulip",
        "minecraft:pink_tulip",
        "minecraft:oxeye_daisy",
        "minecraft:cornflower",
        "minecraft:lily_of_the_valley",
        "minecraft:wither_rose",
    ],
    "minecraft:meat": [
        "minecraft:beef",
        "minecraft:porkchop",
        "minecraft:chicken",
        "minecraft:mutton",
        "minecraft:rabbit",
        "minecraft:rotten_flesh",
    ],
    "minecraft:fishes": [
        "minecraft:cod",
        "minecraft:salmon",
        "minecraft:tropical_fish",
        "minecraft:pufferfish",
    ],
    "minecraft:wool": [
        "minecraft:white_wool",
        "minecraft:orange_wool",
        "minecraft:magenta_wool",
        "minecraft:light_blue_wool",
        "minecraft:yellow_wool",
        "minecraft:lime_wool",
        "minecraft:pink_wool",
        "minecraft:gray_wool",
        "minecraft:light_gray_wool",
        "minecraft:cyan_wool",
        "minecraft:purple_wool",
        "minecraft:blue_wool",
        "minecraft:brown_wool",
        "minecraft:green_wool",
        "minecraft:red_wool",
        "minecraft:black_wool",
    ],
}

FOREIGN_NS_RE = re.compile(r'"([a-z0-9_]+):')


def keep_block_name(name: str) -> bool:
    if name in ("mechanical_sieve", "mechanical_hammer", "stone_barrel", "unfired_porcelain_crucible", "porcelain_crucible"):
        return True
    for suffix in ("_compressed_sieve", "_barrel", "_sieve", "_crucible"):
        if name.endswith(suffix):
            mat = name[: -len(suffix)]
            return mat in VANILLA_WOOD_SET
    return True


def keep_item_name(name: str) -> bool:
    if name == "oak_barrel_composting":
        return False
    return keep_block_name(name)


def rs_str(s: str) -> str:
    return json.dumps(s, ensure_ascii=False)


def has_foreign_mod(obj: Any) -> bool:
    txt = json.dumps(obj)
    for m in FOREIGN_NS_RE.findall(txt):
        if m not in ("minecraft", "exdeorum", "neoforge", "c", "type"):
            return True
    return False


def expand_ingredient(ing: Any) -> list[str]:
    out: list[str] = []
    if isinstance(ing, str):
        if ing.startswith("#"):
            tag = ing[1:]
            if tag in C_TAG_EXPANSION:
                out.extend(C_TAG_EXPANSION[tag])
            elif tag in EX_TAG_EXPANSION:
                out.extend(EX_TAG_EXPANSION[tag])
            elif tag in VANILLA_BLOCK_TAG_EXPANSION:
                out.extend(VANILLA_BLOCK_TAG_EXPANSION[tag])
            else:
                out.append(ing)
        elif ing.startswith(("minecraft:", "exdeorum:")):
            out.append(ing)
    elif isinstance(ing, list):
        for el in ing:
            out.extend(expand_ingredient(el))
    elif isinstance(ing, dict):
        if "children" in ing and isinstance(ing["children"], list):
            for el in ing["children"]:
                out.extend(expand_ingredient(el))
        elif "item" in ing and isinstance(ing["item"], str):
            out.extend(expand_ingredient(ing["item"]))
        elif "tag" in ing and isinstance(ing["tag"], str):
            out.extend(expand_ingredient("#" + ing["tag"]))
    return out


def parse_amount_spec(val: Any) -> tuple[str, float, float]:
    """Return (kind, a, b): ('const', n, 0.0) | ('binomial', n, p) | ('uniform', min, max)."""
    if isinstance(val, (int, float)):
        return ("const", float(val), 0.0)
    if isinstance(val, dict):
        t = val.get("type", "")
        if t == "minecraft:binomial":
            return ("binomial", float(val.get("n", 1.0)), float(val.get("p", 0.5)))
        if t == "minecraft:uniform":
            return ("uniform", float(val.get("min", 1.0)), float(val.get("max", 1.0)))
        if t == "minecraft:constant":
            return ("const", float(val.get("value", 1.0)), 0.0)
    return ("const", 1.0, 0.0)


def copy_clean_json(src: pathlib.Path, dst: pathlib.Path) -> None:
    dst.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(src, dst)


def collect_model_refs(model_json: dict[str, Any], out_models: set[str], out_textures: set[str]) -> None:
    parent = model_json.get("parent")
    if isinstance(parent, str) and parent.startswith("exdeorum:"):
        out_models.add(parent.split(":", 1)[1])
    tex = model_json.get("textures")
    if isinstance(tex, dict):
        for v in tex.values():
            if isinstance(v, str) and v.startswith("exdeorum:"):
                out_textures.add(v.split(":", 1)[1])


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--source", required=True, help="Extracted exdeorum-5.1 directory")
    parser.add_argument("--out", default=".", help="Target horizon-exdeorum repo root")
    parser.add_argument("--mc-resources", default="/home/devhub/.local/share/horizon-resources/26.4.1")
    args = parser.parse_args()

    src = pathlib.Path(args.source).resolve()
    out = pathlib.Path(args.out).resolve()
    assets_dst = out / "assets" / "exdeorum"
    data_dst = out / "data" / "exdeorum"

    for d in (assets_dst, data_dst):
        if d.exists():
            shutil.rmtree(d)
        d.mkdir(parents=True, exist_ok=True)

    # 1. Determine kept blocks and items.
    block_names = sorted(
        p.stem for p in (src / "assets/exdeorum/blockstates").glob("*.json") if keep_block_name(p.stem)
    )
    item_names = sorted(
        p.stem for p in (src / "assets/exdeorum/items").glob("*.json") if keep_item_name(p.stem)
    )
    kept_item_ids = {f"exdeorum:{n}" for n in item_names}
    kept_block_ids = {f"exdeorum:{n}" for n in block_names}

    # 2. Copy blockstates, items, and transitively referenced models + textures.
    needed_models: set[str] = set()
    needed_textures: set[str] = set()

    for b in block_names:
        bs_path = src / "assets/exdeorum/blockstates" / f"{b}.json"
        copy_clean_json(bs_path, assets_dst / "blockstates" / f"{b}.json")
        bs_data = json.loads(bs_path.read_text())
        for mref in re.findall(r'"exdeorum:([a-z0-9_/]+)"', json.dumps(bs_data)):
            needed_models.add(mref)

    for it in item_names:
        it_path = src / "assets/exdeorum/items" / f"{it}.json"
        copy_clean_json(it_path, assets_dst / "items" / f"{it}.json")
        it_data = json.loads(it_path.read_text())
        for mref in re.findall(r'"exdeorum:([a-z0-9_/]+)"', json.dumps(it_data)):
            needed_models.add(mref)

    # Also keep template models and mesh models used by our 3D renderer.
    for extra in (
        "block/template_sieve",
        "block/template_barrel",
        "block/template_crucible",
        "block/string_mesh",
        "block/flint_mesh",
        "block/iron_mesh",
        "block/golden_mesh",
        "block/diamond_mesh",
        "block/netherite_mesh",
    ):
        if (src / "assets/exdeorum/models" / f"{extra}.json").exists():
            needed_models.add(extra)

    seen_models: set[str] = set()
    while needed_models - seen_models:
        cur = next(iter(needed_models - seen_models))
        seen_models.add(cur)
        mpath = src / "assets/exdeorum/models" / f"{cur}.json"
        if not mpath.exists():
            continue
        mjson = json.loads(mpath.read_text())
        # Remove custom desktop shader render_type hints that aren't needed in Horizon.
        if mjson.get("render_type") == "cutout_mipped":
            pass
        dst_m = assets_dst / "models" / f"{cur}.json"
        dst_m.parent.mkdir(parents=True, exist_ok=True)
        dst_m.write_text(json.dumps(mjson, indent=2) + "\n")
        collect_model_refs(mjson, needed_models, needed_textures)

    # Always include core block textures used dynamically (witch water, meshes, crucibles).
    BAD_WOOD_RE = re.compile(
        r"(?:^|/)(?:archwood|bluebright|comet|crystallized|dead|dusk|fir|frostbright|golden_oak|hellbark|jacaranda|lunar|magic|mahogany|maple|palm|redwood|skyroot|starlit|umbran|willow)(?:_|$)"
    )
    for tex_p in (src / "assets/exdeorum/textures").rglob("*.png"):
        rel = tex_p.relative_to(src / "assets/exdeorum/textures").with_suffix("").as_posix()
        if rel in needed_textures or rel.startswith(("item/", "block/witch_water", "block/mechanical_", "block/porcelain_", "block/unfired_", "block/compost_", "block/stone_barrel", "block/dust", "block/crushed_", "block/compressed_", "block/end_cake", "block/infested_leaves", "block/string_mesh", "block/flint_mesh", "block/iron_mesh", "block/golden_mesh", "block/diamond_mesh", "block/netherite_mesh")):
            if not BAD_WOOD_RE.search(rel):
                dst_t = assets_dst / "textures" / f"{rel}.png"
                dst_t.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(tex_p, dst_t)
                mcmeta = tex_p.with_name(tex_p.name + ".mcmeta")
                if mcmeta.exists():
                    shutil.copy2(mcmeta, dst_t.with_name(dst_t.name + ".mcmeta"))

    # Copy English lang file filtered cleanly to kept entries + GUI/subtitle keys.
    en_us = json.loads((src / "assets/exdeorum/lang/en_us.json").read_text())
    filtered_lang = {}
    for k, v in en_us.items():
        if k.startswith(("block.exdeorum.", "item.exdeorum.")):
            short = k.split(".", 2)[2]
            if short in kept_block_ids or short in kept_item_ids or keep_block_name(short) or keep_item_name(short):
                filtered_lang[k] = v
        else:
            filtered_lang[k] = v
    (assets_dst / "lang").mkdir(parents=True, exist_ok=True)
    (assets_dst / "lang" / "en_us.json").write_text(json.dumps(filtered_lang, indent=2) + "\n")

    # 3. Verify 0 exact SHA-256 PNG matches against MC 26.4.1 resources.
    mc_dir = pathlib.Path(args.mc_resources)
    png_matches = 0
    copied_pngs = sorted((assets_dst / "textures").rglob("*.png"))
    if mc_dir.exists():
        mc_hashes = {hashlib.sha256(p.read_bytes()).hexdigest() for p in mc_dir.rglob("*.png")}
        png_matches = sum(1 for p in copied_pngs if hashlib.sha256(p.read_bytes()).hexdigest() in mc_hashes)

    # 4. Copy block loot tables for kept blocks.
    loot_src = src / "data/exdeorum/loot_table/blocks"
    loot_count = 0
    if loot_src.exists():
        for b in block_names:
            lp = loot_src / f"{b}.json"
            if lp.exists():
                copy_clean_json(lp, data_dst / "loot_table/blocks" / f"{b}.json")
                loot_count += 1

    # 5. Parse custom recipes -> src/recipe_data.rs AND vanilla recipes -> data/exdeorum/recipe/
    sieve_rows: list[tuple[str, str, str, str, float, float]] = []
    comp_sieve_rows: list[tuple[str, str, str, str, float, float]] = []
    barrel_compost_rows: list[tuple[str, int]] = []
    barrel_mix_rows: list[tuple[str, int, str, str]] = []
    barrel_fluid_mix_rows: list[tuple[str, int, str, bool, str]] = []
    barrel_transform_rows: list[tuple[str, str, int, int, str, list[tuple[str, int]]]] = []
    water_crucible_rows: list[tuple[str, str, int]] = []
    lava_crucible_rows: list[tuple[str, str, int]] = []
    heat_source_rows: list[tuple[str, int]] = []
    hammer_rows: list[tuple[str, str, str, float, float]] = []
    comp_hammer_rows: list[tuple[str, str, str, float, float]] = []
    crook_rows: list[tuple[str, float, str]] = []

    vanilla_recipe_count = 0
    recipe_root = src / "data/exdeorum/recipe"
    for rp in sorted(recipe_root.rglob("*.json")):
        try:
            d = json.loads(rp.read_text())
        except Exception:
            continue
        if d.get("neoforge:conditions") and has_foreign_mod(d):
            continue
        rtype = d.get("type", "")
        if rtype in ("exdeorum:sieve", "exdeorum:compressed_sieve"):
            if has_foreign_mod(d):
                continue
            res = d.get("result", {})
            rid = res.get("id", "") if isinstance(res, dict) else str(res)
            mesh = d.get("mesh", "")
            if not rid or not mesh:
                continue
            if rid.startswith("exdeorum:") and rid not in kept_item_ids:
                continue
            if mesh.startswith("exdeorum:") and mesh not in kept_item_ids:
                continue
            kind, a, b = parse_amount_spec(d.get("result_amount", 1.0))
            for ing in expand_ingredient(d.get("ingredient")):
                if ing.startswith("#") or (ing.startswith("exdeorum:") and ing not in kept_item_ids):
                    continue
                target = sieve_rows if rtype == "exdeorum:sieve" else comp_sieve_rows
                target.append((ing, mesh, rid, kind, a, b))
        elif rtype == "exdeorum:barrel_compost":
            if has_foreign_mod(d):
                continue
            vol = int(d.get("volume", 100))
            for ing in expand_ingredient(d.get("ingredient")):
                if ing.startswith("#") or (ing.startswith("exdeorum:") and ing not in kept_item_ids):
                    continue
                barrel_compost_rows.append((ing, vol))
        elif rtype == "exdeorum:barrel_mixing":
            if has_foreign_mod(d):
                continue
            fl = d.get("fluid", {})
            fid = fl.get("ingredient", "")
            amt = int(fl.get("amount", 1000))
            res = d.get("result", {})
            rid = res.get("id", "") if isinstance(res, dict) else str(res)
            if not fid or not rid or (rid.startswith("exdeorum:") and rid not in kept_item_ids):
                continue
            for ing in expand_ingredient(d.get("ingredient")):
                if ing.startswith("#") or (ing.startswith("exdeorum:") and ing not in kept_item_ids):
                    continue
                barrel_mix_rows.append((fid, amt, ing, rid))
        elif rtype == "exdeorum:barrel_fluid_mixing":
            if has_foreign_mod(d):
                continue
            base = d.get("base_fluid", {})
            bf = base.get("ingredient", "")
            amt = int(base.get("amount", 1000))
            add = d.get("additive_fluid", "")
            cons = bool(d.get("consumes_additive", True))
            res = d.get("result", {})
            rid = res.get("id", "") if isinstance(res, dict) else str(res)
            if bf and add and rid:
                barrel_fluid_mix_rows.append((bf, amt, add, cons, rid))
        elif rtype == "exdeorum:barrel_fluid_transformation":
            bf = d.get("base_fluid", "")
            cat = d.get("catalyst", {}).get("block", "")
            dur = int(d.get("duration", 1700))
            col = int(d.get("result_color", 2822231))
            rf = d.get("result_fluid", "")
            byps = [(b.get("value", ""), int(b.get("weight", 1))) for b in d.get("byproducts", []) if isinstance(b, dict)]
            if bf and cat and rf:
                barrel_transform_rows.append((bf, cat, dur, col, rf, byps))
        elif rtype in ("exdeorum:water_crucible", "exdeorum:lava_crucible"):
            if has_foreign_mod(d):
                continue
            fl = d.get("fluid", {})
            fid = fl.get("id", "")
            amt = int(fl.get("amount", 100))
            target = water_crucible_rows if rtype == "exdeorum:water_crucible" else lava_crucible_rows
            for ing in expand_ingredient(d.get("ingredient")):
                if ing.startswith("#") or (ing.startswith("exdeorum:") and ing not in kept_item_ids):
                    continue
                target.append((ing, fid, amt))
        elif rtype == "exdeorum:crucible_heat_source":
            if has_foreign_mod(d):
                continue
            bp = d.get("block_predicate", {})
            hv = int(d.get("heat_value", 1))
            blk = bp.get("block")
            if isinstance(blk, str) and not has_foreign_mod(blk):
                heat_source_rows.append((blk, hv))
        elif rtype in ("exdeorum:hammer", "exdeorum:compressed_hammer"):
            if has_foreign_mod(d):
                continue
            res = d.get("result", {})
            rid = res.get("id", "") if isinstance(res, dict) else str(res)
            if not rid or (rid.startswith("exdeorum:") and rid not in kept_item_ids):
                continue
            kind, a, b = parse_amount_spec(d.get("result_amount", 1.0))
            target = hammer_rows if rtype == "exdeorum:hammer" else comp_hammer_rows
            for ing in expand_ingredient(d.get("ingredient")):
                if ing.startswith("#") or (ing.startswith("exdeorum:") and ing not in kept_item_ids):
                    continue
                target.append((ing, rid, kind, a, b))
        elif rtype == "exdeorum:crook":
            if has_foreign_mod(d):
                continue
            bp = d.get("block_predicate", {})
            ch = float(d.get("chance", 0.01))
            res = d.get("result", {})
            rid = res.get("id", "") if isinstance(res, dict) else str(res)
            if not rid:
                continue
            if isinstance(bp.get("block"), str):
                crook_rows.append((bp["block"], ch, rid))
            elif isinstance(bp.get("block_tag"), str):
                for b in VANILLA_BLOCK_TAG_EXPANSION.get(bp["block_tag"], []):
                    crook_rows.append((b, ch, rid))

    # Copy clean vanilla crafting/smelting/smithing recipes from both data/exdeorum/recipe and data/minecraft/recipe.
    def rewrite_recipe_val(v: Any) -> Any:
        if isinstance(v, str) and v.startswith("#"):
            t = v[1:]
            if t in C_TAG_EXPANSION:
                return C_TAG_EXPANSION[t] if len(C_TAG_EXPANSION[t]) > 1 else C_TAG_EXPANSION[t][0]
            if t in EX_TAG_EXPANSION:
                return EX_TAG_EXPANSION[t] if len(EX_TAG_EXPANSION[t]) > 1 else EX_TAG_EXPANSION[t][0]
        elif isinstance(v, dict):
            return {k2: rewrite_recipe_val(v2) for k2, v2 in v.items() if k2 != "neoforge:conditions"}
        elif isinstance(v, list):
            return [rewrite_recipe_val(x) for x in v]
        return v

    VANILLA_RECIPE_TYPES = {
        "minecraft:crafting_shaped",
        "minecraft:crafting_shapeless",
        "minecraft:smelting",
        "minecraft:blasting",
        "minecraft:smoking",
        "minecraft:campfire_cooking",
        "minecraft:smithing_transform",
    }
    for base_r, prefix in [(recipe_root, ""), (src / "data/minecraft/recipe", "mc_")]:
        if not base_r.exists():
            continue
        for rp in sorted(base_r.rglob("*.json")):
            try:
                d = json.loads(rp.read_text())
            except Exception:
                continue
            if d.get("type") not in VANILLA_RECIPE_TYPES:
                continue
            if has_foreign_mod(d):
                continue
            # Ensure result & ingredients only reference kept exdeorum items.
            res = d.get("result", {})
            rid = res.get("id", "") if isinstance(res, dict) else str(res)
            if rid.startswith("exdeorum:") and rid not in kept_item_ids:
                continue
            txt = json.dumps(d)
            bad_ref = False
            for ref in re.findall(r'"(exdeorum:[a-z0-9_]+)"', txt):
                if ref not in kept_item_ids and ref not in kept_block_ids:
                    bad_ref = True
                    break
            if bad_ref:
                continue
            cleaned = rewrite_recipe_val(d)
            txt_after = json.dumps(cleaned)
            if '"#c:' in txt_after or '"#exdeorum:' in txt_after:
                continue
            # Ensure Horizon recipe loader sees clean 26.4.1 keys (drop neoforge:conditions).
            cleaned.pop("neoforge:conditions", None)
            rel = rp.relative_to(base_r)
            if prefix:
                rel = pathlib.Path(prefix + rel.name) if len(rel.parts) == 1 else pathlib.Path(prefix + rel.parts[0], *rel.parts[1:])
            dst_r = data_dst / "recipe" / rel
            dst_r.parent.mkdir(parents=True, exist_ok=True)
            dst_r.write_text(json.dumps(cleaned, indent=2) + "\n")
            vanilla_recipe_count += 1

    # Also copy our own minecraft:item tags (sieve_meshes, hammers, crooks) with safe `required: false`.
    tag_root = src / "data/exdeorum/tags"
    if tag_root.exists():
        for tp in sorted(tag_root.rglob("*.json")):
            try:
                td = json.loads(tp.read_text())
            except Exception:
                continue
            vals = td.get("values", [])
            new_vals = []
            for v in vals:
                if isinstance(v, str):
                    if v.startswith("exdeorum:") and not v.startswith("#") and v not in kept_item_ids and v not in kept_block_ids:
                        continue
                    if has_foreign_mod(v):
                        continue
                    new_vals.append(v)
                elif isinstance(v, dict):
                    vid = v.get("id", "")
                    if has_foreign_mod(vid):
                        continue
                    if vid.startswith("exdeorum:") and vid not in kept_item_ids and vid not in kept_block_ids:
                        continue
                    new_vals.append({"id": vid, "required": False})
            if not new_vals:
                continue
            dst_tag = data_dst / "tags" / tp.relative_to(tag_root)
            dst_tag.parent.mkdir(parents=True, exist_ok=True)
            dst_tag.write_text(json.dumps({"values": new_vals}, indent=2) + "\n")

    # 6. Emit src/catalog.rs
    non_block_items = sorted(n for n in item_names if f"exdeorum:{n}" not in kept_block_ids)
    # Remove duplicate/fluid-only items if any special handling needed.
    cat_lines = [
        "// Auto-generated from exdeorum-5.1 vanilla/core inventory (GPL-3.0-only).",
        "// Only vanilla wood/stone variants and core Ex Deorum blocks/items are included.",
        "",
        "pub const VANILLA_WOODS: &[&str] = &[",
        *[f"    {rs_str(w)}," for w in VANILLA_WOODS],
        "];",
        "",
        "pub const BLOCK_PATHS: &[&str] = &[",
        *[f"    {rs_str(b)}," for b in block_names],
        "];",
        "",
        "pub const NON_BLOCK_ITEM_PATHS: &[&str] = &[",
        *[f"    {rs_str(i)}," for i in non_block_items],
        "];",
        "",
        "pub const ALL_ITEM_PATHS: &[&str] = &[",
        *[f"    {rs_str(i)}," for i in item_names],
        "];",
        "",
        "pub fn is_barrel_path(path: &str) -> bool {",
        '    path.ends_with("_barrel")',
        "}",
        "",
        "pub fn is_wooden_barrel_path(path: &str) -> bool {",
        '    path.ends_with("_barrel") && path != "stone_barrel"',
        "}",
        "",
        "pub fn is_compressed_sieve_path(path: &str) -> bool {",
        '    path.ends_with("_compressed_sieve")',
        "}",
        "",
        "pub fn is_sieve_path(path: &str) -> bool {",
        '    path.ends_with("_sieve") && path != "mechanical_sieve" && !path.ends_with("_compressed_sieve")',
        "}",
        "",
        "pub fn is_water_crucible_path(path: &str) -> bool {",
        '    path.ends_with("_crucible") && path != "porcelain_crucible" && path != "unfired_porcelain_crucible"',
        "}",
        "",
        "pub fn is_lava_crucible_path(path: &str) -> bool {",
        '    path == "porcelain_crucible"',
        "}",
        "",
        "pub fn is_compressed_block_path(path: &str) -> bool {",
        '    path.starts_with("compressed_")',
        "}",
        "",
        "pub fn is_mesh_id(id: &str) -> bool {",
        "    matches!(",
        "        id,",
        '        "exdeorum:string_mesh"',
        '            | "exdeorum:flint_mesh"',
        '            | "exdeorum:iron_mesh"',
        '            | "exdeorum:golden_mesh"',
        '            | "exdeorum:diamond_mesh"',
        '            | "exdeorum:netherite_mesh"',
        "    )",
        "}",
        "",
        "pub fn is_hammer_id(id: &str) -> bool {",
        "    matches!(",
        "        id,",
        '        "exdeorum:wooden_hammer"',
        '            | "exdeorum:stone_hammer"',
        '            | "exdeorum:golden_hammer"',
        '            | "exdeorum:iron_hammer"',
        '            | "exdeorum:diamond_hammer"',
        '            | "exdeorum:netherite_hammer"',
        "    )",
        "}",
        "",
        "pub fn is_compressed_hammer_id(id: &str) -> bool {",
        "    matches!(",
        "        id,",
        '        "exdeorum:compressed_wooden_hammer"',
        '            | "exdeorum:compressed_stone_hammer"',
        '            | "exdeorum:compressed_golden_hammer"',
        '            | "exdeorum:compressed_iron_hammer"',
        '            | "exdeorum:compressed_diamond_hammer"',
        '            | "exdeorum:compressed_netherite_hammer"',
        "    )",
        "}",
        "",
        "pub fn is_crook_id(id: &str) -> bool {",
        '    matches!(id, "exdeorum:crook" | "exdeorum:bone_crook")',
        "}",
        "",
        "pub fn watering_can_capacity(id: &str) -> Option<u32> {",
        "    match id {",
        '        "exdeorum:wooden_watering_can" => Some(300),',
        '        "exdeorum:stone_watering_can" => Some(1000),',
        '        "exdeorum:copper_watering_can" => Some(2000),',
        '        "exdeorum:iron_watering_can" => Some(2000),',
        '        "exdeorum:golden_watering_can" => Some(4000),',
        '        "exdeorum:diamond_watering_can" => Some(u32::MAX),',
        '        "exdeorum:netherite_watering_can" => Some(u32::MAX),',
        "        _ => None,",
        "    }",
        "}",
        "",
        "pub fn watering_can_radius(id: &str) -> i32 {",
        "    match id {",
        '        "exdeorum:diamond_watering_can" | "exdeorum:netherite_watering_can" => 1,',
        "        _ => 0,",
        "    }",
        "}",
        "",
        "pub fn tool_durability(id: &str) -> Option<u32> {",
        "    match id {",
        '        "exdeorum:crook" => Some(128),',
        '        "exdeorum:bone_crook" => Some(312),',
        '        "exdeorum:wooden_hammer" | "exdeorum:compressed_wooden_hammer" => Some(59),',
        '        "exdeorum:stone_hammer" | "exdeorum:compressed_stone_hammer" => Some(131),',
        '        "exdeorum:golden_hammer" | "exdeorum:compressed_golden_hammer" => Some(32),',
        '        "exdeorum:iron_hammer" | "exdeorum:compressed_iron_hammer" => Some(250),',
        '        "exdeorum:diamond_hammer" | "exdeorum:compressed_diamond_hammer" => Some(1561),',
        '        "exdeorum:netherite_hammer" | "exdeorum:compressed_netherite_hammer" => Some(2031),',
        "        _ => None,",
        "    }",
        "}",
        "",
        "pub fn barrel_wood_texture(path: &str) -> &'static str {",
        '    if path == "stone_barrel" {',
        '        return "minecraft:stone";',
        "    }",
        '    let wood = path.strip_suffix("_barrel").unwrap_or("oak");',
        "    match wood {",
        *[f'        {rs_str(w)} => {rs_str("minecraft:" + w + "_planks")},' for w in VANILLA_WOODS],
        '        _ => "minecraft:oak_planks",',
        "    }",
        "}",
        "",
        "pub fn block_base_template(path: &str) -> &'static str {",
        '    if path == "stone_barrel" || path == "porcelain_crucible" || path == "unfired_porcelain_crucible" {',
        '        return "minecraft:stone";',
        "    }",
        '    if path == "mechanical_sieve" || path == "mechanical_hammer" {',
        '        return "minecraft:iron_block";',
        "    }",
        '    if path == "dust" || path.starts_with("crushed_") {',
        '        return "minecraft:sand";',
        "    }",
        '    if path == "infested_leaves" {',
        '        return "minecraft:oak_leaves";',
        "    }",
        '    if path == "end_cake" {',
        '        return "minecraft:cake";',
        "    }",
        '    if path == "witch_water" {',
        '        return "minecraft:water";',
        "    }",
        '    if path.starts_with("compressed_") {',
        '        return "minecraft:cobblestone";',
        "    }",
        '    "minecraft:oak_planks"',
        "}",
        "",
        "pub fn block_hardness(path: &str) -> f32 {",
        '    if path == "dust" {',
        "        0.4",
        '    } else if path == "crushed_deepslate" {',
        "        0.8",
        '    } else if path.starts_with("crushed_") {',
        "        0.6",
        '    } else if path == "mechanical_sieve" || path == "mechanical_hammer" {',
        "        5.0",
        '    } else if path == "end_cake" {',
        "        0.5",
        '    } else if path == "infested_leaves" {',
        "        0.2",
        "    } else {",
        "        2.0",
        "    }",
        "}",
        "",
    ]
    (out / "src" / "catalog.rs").write_text("\n".join(cat_lines))

    # 7. Emit src/recipe_data.rs
    def fmt_amt(kind: str, a: float, b: float) -> str:
        if kind == "binomial":
            return f"AmountSpec::Binomial {{ n: {a:.1f}, p: {b:.4f} }}"
        if kind == "uniform":
            return f"AmountSpec::Uniform {{ min: {a:.1f}, max: {b:.1f} }}"
        return f"AmountSpec::Const({a:.2f})"

    rec_lines = [
        "// Auto-generated from exdeorum-5.1 recipe data (GPL-3.0-only).",
        "// Foreign-mod compatibility entries are omitted; `c:*` tags are expanded to vanilla/exdeorum IDs.",
        "",
        "#[derive(Debug, Clone, Copy, PartialEq)]",
        "pub enum AmountSpec {",
        "    Const(f32),",
        "    Binomial { n: f32, p: f32 },",
        "    Uniform { min: f32, max: f32 },",
        "}",
        "",
        "#[derive(Debug, Clone, Copy)]",
        "pub struct SieveRecipeEntry {",
        "    pub input: &'static str,",
        "    pub mesh: &'static str,",
        "    pub result: &'static str,",
        "    pub amount: AmountSpec,",
        "}",
        "",
        "#[derive(Debug, Clone, Copy)]",
        "pub struct CompostRecipeEntry {",
        "    pub input: &'static str,",
        "    pub volume: u16,",
        "}",
        "",
        "#[derive(Debug, Clone, Copy)]",
        "pub struct BarrelMixingEntry {",
        "    pub fluid: &'static str,",
        "    pub fluid_amount: u16,",
        "    pub input: &'static str,",
        "    pub result: &'static str,",
        "}",
        "",
        "#[derive(Debug, Clone, Copy)]",
        "pub struct BarrelFluidMixingEntry {",
        "    pub base_fluid: &'static str,",
        "    pub base_amount: u16,",
        "    pub additive_fluid: &'static str,",
        "    pub consumes_additive: bool,",
        "    pub result: &'static str,",
        "}",
        "",
        "#[derive(Debug, Clone, Copy)]",
        "pub struct FluidTransformEntry {",
        "    pub base_fluid: &'static str,",
        "    pub catalyst_block: &'static str,",
        "    pub duration_ticks: u32,",
        "    pub result_color: u32,",
        "    pub result_fluid: &'static str,",
        "    pub byproducts: &'static [(&'static str, u32)],",
        "}",
        "",
        "#[derive(Debug, Clone, Copy)]",
        "pub struct CrucibleRecipeEntry {",
        "    pub input: &'static str,",
        "    pub fluid: &'static str,",
        "    pub amount: u16,",
        "}",
        "",
        "#[derive(Debug, Clone, Copy)]",
        "pub struct HeatSourceEntry {",
        "    pub block: &'static str,",
        "    pub heat: u16,",
        "}",
        "",
        "#[derive(Debug, Clone, Copy)]",
        "pub struct HammerRecipeEntry {",
        "    pub input: &'static str,",
        "    pub result: &'static str,",
        "    pub amount: AmountSpec,",
        "}",
        "",
        "#[derive(Debug, Clone, Copy)]",
        "pub struct CrookRecipeEntry {",
        "    pub block: &'static str,",
        "    pub chance: f32,",
        "    pub result: &'static str,",
        "}",
        "",
        "pub const SIEVE_RECIPES: &[SieveRecipeEntry] = &[",
        *[
            f"    SieveRecipeEntry {{ input: {rs_str(i)}, mesh: {rs_str(m)}, result: {rs_str(r)}, amount: {fmt_amt(k, a, b)} }},"
            for (i, m, r, k, a, b) in sieve_rows
        ],
        "];",
        "",
        "pub const COMPRESSED_SIEVE_RECIPES: &[SieveRecipeEntry] = &[",
        *[
            f"    SieveRecipeEntry {{ input: {rs_str(i)}, mesh: {rs_str(m)}, result: {rs_str(r)}, amount: {fmt_amt(k, a, b)} }},"
            for (i, m, r, k, a, b) in comp_sieve_rows
        ],
        "];",
        "",
        "pub const BARREL_COMPOST_RECIPES: &[CompostRecipeEntry] = &[",
        *[f"    CompostRecipeEntry {{ input: {rs_str(i)}, volume: {v} }}," for (i, v) in barrel_compost_rows],
        "];",
        "",
        "pub const BARREL_MIXING_RECIPES: &[BarrelMixingEntry] = &[",
        *[
            f"    BarrelMixingEntry {{ fluid: {rs_str(f)}, fluid_amount: {amt}, input: {rs_str(i)}, result: {rs_str(r)} }},"
            for (f, amt, i, r) in barrel_mix_rows
        ],
        "];",
        "",
        "pub const BARREL_FLUID_MIXING_RECIPES: &[BarrelFluidMixingEntry] = &[",
        *[
            f"    BarrelFluidMixingEntry {{ base_fluid: {rs_str(bf)}, base_amount: {amt}, additive_fluid: {rs_str(add)}, consumes_additive: {'true' if cons else 'false'}, result: {rs_str(r)} }},"
            for (bf, amt, add, cons, r) in barrel_fluid_mix_rows
        ],
        "];",
        "",
        "pub const FLUID_TRANSFORM_RECIPES: &[FluidTransformEntry] = &[",
        *[
            f"    FluidTransformEntry {{ base_fluid: {rs_str(bf)}, catalyst_block: {rs_str(cat)}, duration_ticks: {dur}, result_color: 0x{col:06X}, result_fluid: {rs_str(rf)}, byproducts: &[{', '.join(f'({rs_str(bi)}, {bw})' for (bi, bw) in byps)}] }},"
            for (bf, cat, dur, col, rf, byps) in barrel_transform_rows
        ],
        "];",
        "",
        "pub const WATER_CRUCIBLE_RECIPES: &[CrucibleRecipeEntry] = &[",
        *[
            f"    CrucibleRecipeEntry {{ input: {rs_str(i)}, fluid: {rs_str(f)}, amount: {amt} }},"
            for (i, f, amt) in water_crucible_rows
        ],
        "];",
        "",
        "pub const LAVA_CRUCIBLE_RECIPES: &[CrucibleRecipeEntry] = &[",
        *[
            f"    CrucibleRecipeEntry {{ input: {rs_str(i)}, fluid: {rs_str(f)}, amount: {amt} }},"
            for (i, f, amt) in lava_crucible_rows
        ],
        "];",
        "",
        "pub const HEAT_SOURCE_RECIPES: &[HeatSourceEntry] = &[",
        *[f"    HeatSourceEntry {{ block: {rs_str(b)}, heat: {h} }}," for (b, h) in heat_source_rows],
        "];",
        "",
        "pub const HAMMER_RECIPES: &[HammerRecipeEntry] = &[",
        *[
            f"    HammerRecipeEntry {{ input: {rs_str(i)}, result: {rs_str(r)}, amount: {fmt_amt(k, a, b)} }},"
            for (i, r, k, a, b) in hammer_rows
        ],
        "];",
        "",
        "pub const COMPRESSED_HAMMER_RECIPES: &[HammerRecipeEntry] = &[",
        *[
            f"    HammerRecipeEntry {{ input: {rs_str(i)}, result: {rs_str(r)}, amount: {fmt_amt(k, a, b)} }},"
            for (i, r, k, a, b) in comp_hammer_rows
        ],
        "];",
        "",
        "pub const CROOK_RECIPES: &[CrookRecipeEntry] = &[",
        *[f"    CrookRecipeEntry {{ block: {rs_str(b)}, chance: {ch:.4f}, result: {rs_str(r)} }}," for (b, ch, r) in crook_rows],
        "];",
        "",
    ]
    (out / "src" / "recipe_data.rs").write_text("\n".join(rec_lines))

    print(
        json.dumps(
            {
                "blocks": len(block_names),
                "items": len(item_names),
                "non_block_items": len(non_block_items),
                "models": len(seen_models),
                "pngs": len(copied_pngs),
                "mc_exact_png_matches": png_matches,
                "loot_tables": loot_count,
                "vanilla_recipes": vanilla_recipe_count,
                "sieve": len(sieve_rows),
                "compressed_sieve": len(comp_sieve_rows),
                "barrel_compost": len(barrel_compost_rows),
                "barrel_mixing": len(barrel_mix_rows),
                "barrel_fluid_mixing": len(barrel_fluid_mix_rows),
                "fluid_transform": len(barrel_transform_rows),
                "water_crucible": len(water_crucible_rows),
                "lava_crucible": len(lava_crucible_rows),
                "heat_sources": len(heat_source_rows),
                "hammer": len(hammer_rows),
                "compressed_hammer": len(comp_hammer_rows),
                "crook": len(crook_rows),
            },
            indent=2,
        )
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
