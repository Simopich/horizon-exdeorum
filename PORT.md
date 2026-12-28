# PORT — Ex Deorum (`exdeorum`)

- Upstream: [thedarkcolour/ExDeorum](https://github.com/thedarkcolour/ExDeorum) `5.1` (`GPL-3.0-only`)
- Horizon SDK pin: `32847fd831fbc510add5a2596e3350a8df2d0790` (Minecraft `26.4.1`, Rust `1.99.1`, `API 0.2`)
- Shape: sandboxed WebAssembly (`mod.wasm`), `side = "both"`, pure `horizon-mod-api` (Desktop + Android ARM64/Vulkan + best-effort iOS ARM64/Metal)
- Mode: decompiled-source parity (`cfr 0.152`, allowed under `GPL-3.0-only`)

## Key Parity References

| System | Upstream Source | Constants / Rules | Status |
|---|---|---|---|
| Sieve & Compressed Sieve | `SieveLogic.java`, `SieveBlock.java`, `CompressedSieveBlockEntity.java` | `0.1f` normal, `0.075f` compressed, `+0.17f/eff`, `0.3f` fortune reroll, `5×5` simultaneous range, `SieveBlock.SHAPE`, 694 recipes each | implemented |
| Barrel (Wood & Stone) | `BarrelBlockEntity.java`, `BarrelBlock.java` | `1000` mB fluid/compost, `+0.004`/tick compost, `1700` tick witch water transform over mycelium, `300` tick wooden burn on lava, `250` mB bottles, rain fill, 128 compost / 8 mixing / 5 fluid mixing | implemented |
| Water & Lava Crucible | `AbstractCrucibleBlockEntity.java`, `WaterCrucibleBlockEntity.java`, `LavaCrucibleBlockEntity.java` | `MAX_SOLIDS = 1000`, `MAX_FLUID = 4000`, water melt rate `4`, lava melt rate from 11 heat sources below, 78 water / 9 lava recipes, rain fill | implemented |
| Hammers & Crooks | `HammerItem.java`, `CrookItem.java` | 42 hammer recipes, 13 compressed hammer recipes, 14 crook bonus drops, `player_break_speed` boost | implemented |
| Infested Leaves | `InfestedLeavesBlockEntity.java` | `MAX_PROGRESS = 16000`, `SPREAD_THRESHOLD = 9600`, `PROGRESS_INTERVAL = 80`, `SPREAD_INTERVAL = 40` | implemented |
| Mechanical Hammer | `MechanicalHammerBlockEntity.java` | `40000` FE, `20` FE/t, `TOTAL_PROGRESS = 10000000`, `PROGRESS_INTERVAL = 50000`, `minecraft:generic_9x1` GUI (`3` active + `6` hidden) | implemented |
| Mechanical Sieve | `MechanicalSieveBlockEntity.java` | `40000` FE, `40` FE/t, `0.01f`/tick, `minecraft:generic_9x3` GUI (`22` active + `5` hidden) | implemented |
| End Cake, Spreaders, Watering Cans | `EndCakeBlock.java`, `GrassSpreaderItem.java`, `NyliumSpreaderItem.java`, `WateringCanItem.java` | Eye refill, dirt/netherrack transform, 7 watering can tiers (`300`..infinite, `3×3` wide) | implemented (End teleport uses sound/effect placeholder pending dimension-transfer API check) |
| Custom Shader (`rendertype_tinted_cutout_mipped`) | `assets/exdeorum/shaders/` | Omitted for Android Vulkan / iOS Metal compatibility; uses standard block rendering | adapted |
| Foreign-mod wood variants | `biomesoplenty`, `ars_nouveau`, `blue_skies`, `ae2`, `enderio`, `aether` | Filtered to 12 vanilla woods + stone/porcelain for zero missing-ref warnings | adapted |
