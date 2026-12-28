# Ex Deorum for Horizon (`exdeorum`)

A sandboxed **WebAssembly (`mod.wasm`)** Rust port of [Ex Deorum `5.1`](https://github.com/thedarkcolour/ExDeorum) by `thedarkcolour` (`GPL-3.0-only`) for Horizon (Minecraft `26.4.1`).

Built purely on `horizon-mod-api` (no OS/FFI crates, no `[[native.mixin]]`) so the same package targets Desktop (Windows / Linux / macOS), Android (ARM64 / Vulkan), and best-effort iOS (ARM64 / Metal).

## Features

- **81 blocks & 153 items**: all 12 vanilla wood variants (`oak`, `spruce`, `birch`, `jungle`, `acacia`, `dark_oak`, `mangrove`, `cherry`, `bamboo`, `crimson`, `warped`, `pale_oak`) for **Barrels**, **Sieves**, **Compressed Sieves**, and **Water Crucibles**, plus `stone_barrel`, `unfired_porcelain_crucible`, `porcelain_crucible`, `dust`, `crushed_{blackstone,deepslate,end_stone,netherrack}`, 20 `compressed_*` blocks, `end_cake`, `infested_leaves`, `mechanical_hammer`, `mechanical_sieve`, `witch_water`, crooks, hammers, compressed hammers, 6 meshes, watering cans, silkworms, cooked silkworms, pebbles, ore chunks, porcelain buckets, and soil/nylium spreaders.
- **Sieves & Compressed Sieves**: exact `SieveBlock.SHAPE`, 694 sieve drops and 694 compressed sieve drops, simultaneous multi-sieve neighbor propagation (`5×5` default), efficiency & fortune enchantments, shift-click mesh removal, moss drop cap, comparator output, and Z-fight-free 3D mesh + shrinking input block rendering.
- **Barrels (Wood & Stone)**: 128 composting recipes with RGB color blending (`1000` mB → dirt), fluid storage (`1000` mB water / lava / witch water), bucket & water bottle (`250` mB) transfer, 8 barrel item mixing recipes (`water + dust → clay`, `witch_water + sand → soul_sand`, etc.), 5 fluid mixing recipes (`lava + witch_water → blackstone`, etc.), fluid transformation (`water` over `mycelium` → `witch_water` in `1700` ticks), wooden barrel lava burning, rain collection, comparator output, and Z-fight-free 3D rendering.
- **Water & Lava Crucibles**: 78 water crucible recipes (`4` mB/t + rain collection), 9 lava crucible recipes driven by 11 heat source blocks below, `4000` mB fluid capacity, bucket & water bottle extraction, comparator output, and Z-fight-free 3D rendering.
- **Hammers, Compressed Hammers & Crooks**: 42 hammer recipes, 13 compressed hammer recipes, 14 crook bonus drops (silkworms & saplings from leaves), custom mining speeds via `player_break_speed`.
- **Silkworms & Infested Leaves**: right-click leaves to infest, spreads every `40` ticks once progress reaches `9600`/`16000`, breaks for string.
- **Mechanical Hammer & Mechanical Sieve**: full interactive GUIs (`minecraft:generic_9x1` & `minecraft:generic_9x3`) with energy bars (`40,000` FE), progress bars, tooltips, shift-click (`menu_quick_move`), redstone mode storage, and downward `ITEMS` automation export.
- **End Cake, Watering Cans & Soil Spreaders**: right-click support for `end_cake`, 7 watering can tiers (`300` mB to infinite, `3×3` wide diamond/netherite), `grass_seeds`, `mycelium_spores`, `warped_nylium_spores`, `crimson_nylium_spores`.
- **146 vanilla crafting, smelting, and smithing recipes** and **79 block loot tables**.
- **Server config (`config/exdeorum-server.toml`)** matching `EConfig.java` defaults and bounds.

## Building & Testing

```sh
cargo +1.99.1 test
cargo +1.99.1 clippy --all-targets -- -D warnings
cargo +1.99.1 horizon-mod build --wasm
cargo +1.99.1 horizon-mod check target/horizon-mod/exdeorum.hmod
```

## Asset & License Hygiene

Licensed **GPL-3.0-only**, matching upstream Ex Deorum. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
All `107` included PNG textures originate from Ex Deorum (`0/107` exact SHA-256 matches against Minecraft `26.4.1` textures).

## Credits

Original mod **Ex Deorum** (`5.1`) by **thedarkcolour** (`https://github.com/thedarkcolour/ExDeorum`).
