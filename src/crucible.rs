//! Water & Porcelain Lava Crucible block/block-entity part (`AbstractCrucibleBlockEntity.java` 1:1 parity).

use mod_api::{
    AnalogOutputEvent, BlockClick, BlockEntityPart, BlockEntitySubmitEvent,
    BlockEntityTickEvent, BlockEntityTicksEvent, BlockEntityUpdateTagEvent, BlockPart, ClientHost,
    Compound, FluidBoxOptions, FluidStack, GameMode, Hand, Host, InteractionResult, ItemKey,
    ItemStack, LevelHost, LevelRef, PlayerRef, ServerHost, SoundSource, Tag, UseItemOnEvent,
    UseWithoutItemEvent,
};

use crate::catalog::is_lava_crucible_path;
use crate::current_config;
use crate::rules::{
    BARREL_WATER_BOTTLE_MB, CRUCIBLE_FLUID_BOTTOM, CRUCIBLE_MAX_FLUID, CRUCIBLE_MAX_SOLIDS,
    FLUID_EMPTY, FLUID_LAVA, FLUID_WATER, WATER_CRUCIBLE_MELT_RATE, crucible_fill_y_top,
    find_heat_source, find_lava_crucible, find_water_crucible, step_crucible_melt,
};

const NBT_SOLIDS: &str = "ex_solids";
const NBT_FLUID_AMT: &str = "ex_fluid_amt";
const NBT_SOLID_BLOCK: &str = "ex_solid_block";

// Inner hollow cavity of `template_crucible.json` is `[2..14, 4..16, 2..14]`.
const INNER_MIN_XZ: f32 = 0.128;
const INNER_MAX_XZ: f32 = 0.872;
const INNER_SIZE_XZ: f32 = INNER_MAX_XZ - INNER_MIN_XZ;

pub struct CruciblePart;

impl CruciblePart {
    fn nbt_str(nbt: &Compound, key: &str) -> Option<String> {
        match nbt.get(&key.into()) {
            Some(Tag::String(s)) => {
                let v = s.to_string_lossy();
                if v.is_empty() { None } else { Some(v) }
            }
            _ => None,
        }
    }

    fn nbt_i32(nbt: &Compound, key: &str) -> i32 {
        match nbt.get(&key.into()) {
            Some(Tag::Int(n)) => *n,
            _ => 0,
        }
    }

    fn set_str(nbt: &mut Compound, key: &str, val: Option<&str>) {
        match val {
            Some(s) if !s.is_empty() => {
                nbt.insert(key.into(), Tag::String(s.into()));
            }
            _ => {
                nbt.insert(key.into(), Tag::String("".into()));
            }
        }
    }

    fn is_lava_crucible(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> bool {
        level
            .block(host, pos)
            .map(|b| {
                let id = b.id(host);
                id.strip_prefix("exdeorum:")
                    .is_some_and(is_lava_crucible_path)
            })
            .unwrap_or(false)
    }

    fn lookup_item_key(host: &dyn Host, id: &str) -> Option<ItemKey> {
        let ident = mod_api::Identifier::parse(id).ok()?;
        host.item_key(&ident)
    }

    fn set_player_hand(
        host: &mut dyn ServerHost,
        player: PlayerRef,
        hand: Hand,
        stack: Option<ItemStack>,
    ) {
        let slot = match hand {
            Hand::Main => player.selected_slot(host),
            Hand::Off => Some(40),
        };
        if let Some(s) = slot {
            let _ = player.set_inventory_slot(host, s as u32, stack);
        }
    }

    fn refresh_open_waila(nbt: &mut Compound, is_lava: bool) {
        let mut lines = Vec::new();
        let mut bars = Vec::new();

        let solids = Self::nbt_i32(nbt, NBT_SOLIDS).clamp(0, CRUCIBLE_MAX_SOLIDS as i32);
        let fluid_amt = Self::nbt_i32(nbt, NBT_FLUID_AMT).clamp(0, CRUCIBLE_MAX_FLUID as i32);
        let solid_block = Self::nbt_str(nbt, NBT_SOLID_BLOCK).filter(|s| !s.is_empty());

        if fluid_amt > 0 {
            let (label, color) = if is_lava {
                ("Lava", "#F97316")
            } else {
                ("Water", "#3B82F6")
            };
            bars.push(crate::waila::make_bar(
                format!("{label}: {fluid_amt}/{CRUCIBLE_MAX_FLUID} mB"),
                fluid_amt,
                CRUCIBLE_MAX_FLUID as i32,
                color,
            ));
        }

        if solids > 0 {
            let what = solid_block
                .as_deref()
                .map(crate::waila::humanize_id)
                .unwrap_or_else(|| "Solids".to_owned());
            bars.push(crate::waila::make_bar(
                format!("{what}: {solids}/{CRUCIBLE_MAX_SOLIDS}"),
                solids,
                CRUCIBLE_MAX_SOLIDS as i32,
                "#A1A1AA",
            ));
        }

        if let Some(src) = solid_block {
            lines.push(format!("Melting: {}", crate::waila::humanize_id(&src)));
        }

        crate::waila::apply_open_waila(nbt, lines, bars);
    }

    fn sync_be(host: &mut dyn ServerHost, pos: [i32; 3]) {
        #[cfg(not(test))]
        host.block_entity_sync(pos);
        #[cfg(test)]
        let _ = (host, pos);
    }

    fn handle_use(
        host: &mut dyn ServerHost,
        click: &BlockClick<'_>,
    ) -> Option<InteractionResult> {
        let player = host.player(click.player)?;
        let level = player.level(host)?;
        let pos = click.pos;
        let hand = click.hand;
        let is_creative = player.game_mode(host) == Some(GameMode::Creative);
        let is_lava = Self::is_lava_crucible(host, level, pos);
        let be = host.block_entity(level, pos)?;
        let cfg = current_config();
        let mut nbt = be.data(host).unwrap_or_default();
        let solids = Self::nbt_i32(&nbt, NBT_SOLIDS).clamp(0, CRUCIBLE_MAX_SOLIDS as i32) as u16;
        let fluid_amt =
            Self::nbt_i32(&nbt, NBT_FLUID_AMT).clamp(0, CRUCIBLE_MAX_FLUID as i32) as u16;
        let held = click.stack.cloned();
        let Some(hid) = held.as_ref().map(|s| s.item().id(host)) else {
            return Some(InteractionResult::Pass);
        };
        let at = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.8, pos[2] as f64 + 0.5];

        // 1. Drain 1000 mB with bucket / porcelain bucket
        if (hid == "minecraft:bucket" || hid == "exdeorum:porcelain_bucket") && fluid_amt >= 1000 {
            let rem = fluid_amt - 1000;
            nbt.insert(NBT_FLUID_AMT.into(), Tag::Int(rem as i32));
            Self::refresh_open_waila(&mut nbt, is_lava);
            let _ = be.replace_data(host, nbt);
            let out_bucket = match (hid.as_str(), is_lava) {
                ("minecraft:bucket", true) => "minecraft:lava_bucket",
                ("minecraft:bucket", false) => "minecraft:water_bucket",
                (_, true) => "exdeorum:porcelain_lava_bucket",
                (_, false) => "exdeorum:porcelain_water_bucket",
            };
            if !is_creative
                && let Some(bk) = Self::lookup_item_key(host, out_bucket)
            {
                Self::set_player_hand(host, player, hand, ItemStack::new(bk, 1));
            }
            let snd = if is_lava {
                "minecraft:item.bucket.fill_lava"
            } else {
                "minecraft:item.bucket.fill"
            };
            level.play_sound(host, snd, at, SoundSource::Blocks, 0.9, 1.0);
            Self::sync_be(host, pos);
            return Some(InteractionResult::Success);
        }

        // 2. Drain 250 mB water with glass bottle (water crucibles)
        if !is_lava
            && cfg.allow_water_bottle_transfer
            && hid == "minecraft:glass_bottle"
            && fluid_amt >= BARREL_WATER_BOTTLE_MB
        {
            let rem = fluid_amt - BARREL_WATER_BOTTLE_MB;
            nbt.insert(NBT_FLUID_AMT.into(), Tag::Int(rem as i32));
            Self::refresh_open_waila(&mut nbt, is_lava);
            let _ = be.replace_data(host, nbt);
            if !is_creative
                && let Some(hs) = held
            {
                Self::set_player_hand(host, player, hand, hs.shrink(1));
            }
            if let Some(pk) = Self::lookup_item_key(host, "minecraft:potion")
                && let Some(stack) = ItemStack::new(pk, 1)
            {
                let _ = level.pop_resource(host, pos, stack);
            }
            level.play_sound(
                host,
                "minecraft:item.bottle.fill",
                at,
                SoundSource::Blocks,
                0.8,
                1.0,
            );
            Self::sync_be(host, pos);
            return Some(InteractionResult::Success);
        }

        // 3. Insert meltable solids
        let melt_amt = if is_lava {
            find_lava_crucible(&hid)
        } else {
            find_water_crucible(&hid)
        };
        if let Some(add_mb) = melt_amt
            && solids + add_mb <= CRUCIBLE_MAX_SOLIDS
        {
            nbt.insert(NBT_SOLIDS.into(), Tag::Int((solids + add_mb) as i32));
            let fallback_block = if is_lava {
                "minecraft:cobblestone"
            } else {
                "minecraft:oak_leaves"
            };
            let display = if host.block_key(&hid).is_some() {
                hid.as_str()
            } else {
                fallback_block
            };
            Self::set_str(&mut nbt, NBT_SOLID_BLOCK, Some(display));
            Self::refresh_open_waila(&mut nbt, is_lava);
            let _ = be.replace_data(host, nbt);
            if !is_creative
                && let Some(hs) = held
            {
                Self::set_player_hand(host, player, hand, hs.shrink(1));
            }
            let snd = if is_lava {
                "minecraft:block.stone.place"
            } else {
                "minecraft:block.grass.place"
            };
            level.play_sound(host, snd, at, SoundSource::Blocks, 0.7, 1.0);
            Self::sync_be(host, pos);
            return Some(InteractionResult::Success);
        }

        Some(InteractionResult::Pass)
    }
}

#[mod_api::horizon_part]
impl BlockPart for CruciblePart {
    fn analog_output(&self, level: &dyn LevelHost, event: &mut AnalogOutputEvent) {
        let p3 = [event.pos.x, event.pos.y, event.pos.z];
        if let Some(nbt) = level.block_entity_data_at(p3) {
            let f = Self::nbt_i32(&nbt, NBT_FLUID_AMT);
            event.output = ((f * 15) / CRUCIBLE_MAX_FLUID as i32).clamp(0, 15);
        }
    }

    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        Self::handle_use(host, event.click)
    }

    fn use_item_on(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseItemOnEvent<'_>,
    ) -> Option<InteractionResult> {
        Self::handle_use(host, event.click)
    }
}

#[mod_api::horizon_part]
impl BlockEntityPart for CruciblePart {
    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let pos = event.pos;
        let dim = host.dimension();
        let Some(level) = host.level(dim) else {
            return;
        };
        let is_lava = Self::is_lava_crucible(host, level, pos);
        let cfg = current_config();
        let solids = Self::nbt_i32(&event.entity.nbt, NBT_SOLIDS)
            .clamp(0, CRUCIBLE_MAX_SOLIDS as i32) as u16;
        let fluid_amt = Self::nbt_i32(&event.entity.nbt, NBT_FLUID_AMT)
            .clamp(0, CRUCIBLE_MAX_FLUID as i32) as u16;
        let mut changed = false;

        let rate = if is_lava {
            level
                .block(host, [pos[0], pos[1] - 1, pos[2]])
                .map(|b| find_heat_source(&b.id(host)))
                .unwrap_or(0)
        } else {
            WATER_CRUCIBLE_MELT_RATE
        };

        let (next_solids, next_fluid) = step_crucible_melt(solids, fluid_amt, rate);
        if next_solids != solids || next_fluid != fluid_amt {
            event
                .entity
                .nbt
                .insert(NBT_SOLIDS.into(), Tag::Int(next_solids as i32));
            event
                .entity
                .nbt
                .insert(NBT_FLUID_AMT.into(), Tag::Int(next_fluid as i32));
            if next_solids == 0 {
                Self::set_str(&mut event.entity.nbt, NBT_SOLID_BLOCK, None);
            }
            if next_solids == 0 || (next_fluid / 50) != (fluid_amt / 50) {
                changed = true;
            }
        } else if !is_lava
            && cfg.crucibles_collect_rain_water
            && fluid_amt < CRUCIBLE_MAX_FLUID
            && (level.game_time(host).unwrap_or(0) % 20 == 0)
            && level.is_raining(host).unwrap_or(false)
            && level
                .can_see_sky(host, [pos[0], pos[1] + 1, pos[2]])
                .unwrap_or(false)
        {
            event.entity.nbt.insert(
                NBT_FLUID_AMT.into(),
                Tag::Int((fluid_amt + 10).min(CRUCIBLE_MAX_FLUID) as i32),
            );
            changed = true;
        }

        if changed {
            Self::refresh_open_waila(&mut event.entity.nbt, is_lava);
            Self::sync_be(host, pos);
        }
    }

    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        let mut tag = Compound::new();
        tag.insert(
            NBT_SOLIDS.into(),
            Tag::Int(Self::nbt_i32(&event.entity.nbt, NBT_SOLIDS)),
        );
        tag.insert(
            NBT_FLUID_AMT.into(),
            Tag::Int(Self::nbt_i32(&event.entity.nbt, NBT_FLUID_AMT)),
        );
        let solid = Self::nbt_str(&event.entity.nbt, NBT_SOLID_BLOCK).unwrap_or_default();
        tag.insert(NBT_SOLID_BLOCK.into(), Tag::String(solid.as_str().into()));
        Some(tag)
    }

    fn block_entity_submit(
        &self,
        host: &dyn ClientHost,
        event: &mut BlockEntitySubmitEvent<'_>,
    ) {
        let is_lava = event
            .block
            .strip_prefix("exdeorum:")
            .is_some_and(is_lava_crucible_path);
        let fluid_code = if is_lava { FLUID_LAVA } else { FLUID_WATER };

        let nbt = &event.entity.nbt;
        let solids = Self::nbt_i32(nbt, NBT_SOLIDS).clamp(0, CRUCIBLE_MAX_SOLIDS as i32) as u16;
        let fluid_amt =
            Self::nbt_i32(nbt, NBT_FLUID_AMT).clamp(0, CRUCIBLE_MAX_FLUID as i32) as u16;
        let solid_block = Self::nbt_str(nbt, NBT_SOLID_BLOCK);

        // 1. Render fluid strictly inside `[2..14, 4..14, 2..14]`.
        if fluid_amt > 0 && fluid_code != FLUID_EMPTY {
            let fid = if fluid_code == FLUID_LAVA {
                "minecraft:lava"
            } else {
                "minecraft:water"
            };
            if let Some(fkey) = host.fluid_key(fid) {
                let stack = FluidStack::new(fkey, u32::from(fluid_amt));
                let mut opts = FluidBoxOptions::new(false, 0.0);
                if fluid_code == FLUID_WATER {
                    opts.argb = Some(0xFF3F_76E4);
                }
                let y_top = crucible_fill_y_top(fluid_amt, CRUCIBLE_MAX_FLUID);
                let _ = event.draw.fluid_box(
                    &stack,
                    [
                        INNER_MIN_XZ,
                        CRUCIBLE_FLUID_BOTTOM,
                        INNER_MIN_XZ,
                        INNER_MAX_XZ,
                        y_top,
                        INNER_MAX_XZ,
                    ],
                    opts,
                );
            }
        }

        // 2. Render melting solids stacked slightly inset above the floor.
        if solids > 0 {
            let solid_id = solid_block.as_deref().unwrap_or(if is_lava {
                "minecraft:cobblestone"
            } else {
                "minecraft:oak_leaves"
            });
            let y_top = crucible_fill_y_top(solids, CRUCIBLE_MAX_SOLIDS);
            let h = (y_top - CRUCIBLE_FLUID_BOTTOM).max(0.05);
            if let Some(bkey) = host.block_key(solid_id) {
                event.draw.push();
                event.draw.translate([
                    INNER_MIN_XZ + 0.004,
                    CRUCIBLE_FLUID_BOTTOM + 0.004,
                    INNER_MIN_XZ + 0.004,
                ]);
                event
                    .draw
                    .scale([INNER_SIZE_XZ - 0.008, h * 0.96, INNER_SIZE_XZ - 0.008]);
                let _ = event.draw.block(bkey, &[]);
                event.draw.pop();
            }
        }

        event.draw.keep();
    }
}
