//! Wooden & Stone Barrel block/block-entity part (`BarrelBlockEntity.java` 1:1 parity).

use mod_api::{
    AnalogOutputEvent, BlockClick, BlockEntityPart, BlockEntitySubmitEvent,
    BlockEntityTickEvent, BlockEntityTicksEvent, BlockEntityUpdateTagEvent, BlockPart, ClientHost,
    Compound, FluidBoxOptions, FluidStack, GameMode, Hand, Host, InteractionResult,
    ItemDisplayContext, ItemKey, ItemStack, LevelHost, LevelRef, PlayerRef, ServerHost,
    SoundSource, Tag, UseItemOnEvent, UseWithoutItemEvent,
};

use crate::catalog::is_wooden_barrel_path;
use crate::current_config;
use crate::rules::{
    BARREL_BURN_TICKS, BARREL_FLUID_BOTTOM, BARREL_MAX_CAPACITY, BARREL_WATER_BOTTLE_MB,
    FLUID_EMPTY, FLUID_LAVA, FLUID_WATER, FLUID_WITCH_WATER, barrel_fill_y_top, blend_compost_color,
    compost_color_for_item, find_barrel_fluid_mixing, find_barrel_mixing, find_compost_volume,
    find_fluid_transform, fluid_code_to_id, fluid_id_to_code,
};

const NBT_FLUID: &str = "ex_fluid";
const NBT_FLUID_AMT: &str = "ex_fluid_amt";
const NBT_COMPOST: &str = "ex_compost";
const NBT_PROGRESS: &str = "ex_progress"; // 0..=1000
const NBT_OUTPUT: &str = "ex_output";
const NBT_COLOR: &str = "ex_color"; // packed RGB 0xRRGGBB

// Inner hollow cavity of `template_barrel.json` is `[2..14, 1..16, 2..14]`.
const INNER_MIN_XZ: f32 = 0.128;
const INNER_MAX_XZ: f32 = 0.872;
const INNER_SIZE_XZ: f32 = INNER_MAX_XZ - INNER_MIN_XZ;

pub struct BarrelPart;

impl BarrelPart {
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

    fn is_wooden_barrel(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> bool {
        level
            .block(host, pos)
            .map(|b| {
                let id = b.id(host);
                id.strip_prefix("exdeorum:")
                    .is_some_and(is_wooden_barrel_path)
            })
            .unwrap_or(true)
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

    fn give_or_drop(
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        item_id: &str,
        count: u32,
    ) {
        if let Some(key) = Self::lookup_item_key(host, item_id)
            && let Some(stack) = ItemStack::new(key, count)
        {
            let _ = level.pop_resource(host, pos, stack);
        }
    }

    fn refresh_open_waila(nbt: &mut Compound) {
        let mut lines = Vec::new();
        let mut bars = Vec::new();

        let fluid_code = Self::nbt_i32(nbt, NBT_FLUID) as u8;
        let fluid_amt =
            Self::nbt_i32(nbt, NBT_FLUID_AMT).clamp(0, BARREL_MAX_CAPACITY as i32);
        if fluid_amt > 0 && fluid_code != FLUID_EMPTY {
            let (label, color) = match fluid_code {
                FLUID_WATER => ("Water", "#3B82F6"),
                FLUID_LAVA => ("Lava", "#F97316"),
                FLUID_WITCH_WATER => ("Witch Water", "#7E22CE"),
                _ => ("Fluid", "#3B82F6"),
            };
            bars.push(crate::waila::make_bar(
                format!("{label}: {fluid_amt}/{BARREL_MAX_CAPACITY} mB"),
                fluid_amt,
                BARREL_MAX_CAPACITY as i32,
                color,
            ));
        }

        let compost = Self::nbt_i32(nbt, NBT_COMPOST).clamp(0, BARREL_MAX_CAPACITY as i32);
        if compost > 0 {
            bars.push(crate::waila::make_bar(
                format!("Compost: {compost}/{BARREL_MAX_CAPACITY}"),
                compost,
                BARREL_MAX_CAPACITY as i32,
                "#8D6E63",
            ));
        }

        let progress = Self::nbt_i32(nbt, NBT_PROGRESS).clamp(0, 1000);
        if progress > 0 {
            let pct = ((progress * 100) / 1000).clamp(0, 100);
            bars.push(crate::waila::make_bar(
                format!("Progress: {pct}%"),
                progress,
                1000,
                "#4CAF50",
            ));
        }

        if let Some(out_id) = Self::nbt_str(nbt, NBT_OUTPUT)
            && !out_id.is_empty()
        {
            lines.push(format!("Output: {}", crate::waila::humanize_id(&out_id)));
        }

        crate::waila::apply_open_waila(nbt, lines, bars);
    }

    fn sync_be(host: &mut dyn ServerHost, pos: [i32; 3]) {
        #[cfg(not(test))]
        host.block_entity_sync(pos);
        #[cfg(test)]
        let _ = (host, pos);
    }

    fn bucket_fluid(item_id: &str) -> Option<(u8, &'static str)> {
        match item_id {
            "minecraft:water_bucket" => Some((FLUID_WATER, "minecraft:bucket")),
            "minecraft:lava_bucket" => Some((FLUID_LAVA, "minecraft:bucket")),
            "exdeorum:witch_water_bucket" => Some((FLUID_WITCH_WATER, "minecraft:bucket")),
            "exdeorum:porcelain_water_bucket" => Some((FLUID_WATER, "exdeorum:porcelain_bucket")),
            "exdeorum:porcelain_lava_bucket" => Some((FLUID_LAVA, "exdeorum:porcelain_bucket")),
            "exdeorum:porcelain_witch_water_bucket" => {
                Some((FLUID_WITCH_WATER, "exdeorum:porcelain_bucket"))
            }
            _ => None,
        }
    }

    fn filled_bucket_for(empty_id: &str, fluid_code: u8) -> Option<&'static str> {
        match (empty_id, fluid_code) {
            ("minecraft:bucket", FLUID_WATER) => Some("minecraft:water_bucket"),
            ("minecraft:bucket", FLUID_LAVA) => Some("minecraft:lava_bucket"),
            ("minecraft:bucket", FLUID_WITCH_WATER) => Some("exdeorum:witch_water_bucket"),
            ("exdeorum:porcelain_bucket", FLUID_WATER) => Some("exdeorum:porcelain_water_bucket"),
            ("exdeorum:porcelain_bucket", FLUID_LAVA) => Some("exdeorum:porcelain_lava_bucket"),
            ("exdeorum:porcelain_bucket", FLUID_WITCH_WATER) => {
                Some("exdeorum:porcelain_witch_water_bucket")
            }
            _ => None,
        }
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
        let be = host.block_entity(level, pos)?;
        let cfg = current_config();
        let mut nbt = be.data(host).unwrap_or_default();
        let at = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.8, pos[2] as f64 + 0.5];

        // 1. If barrel holds a completed output item, pop it out!
        if let Some(out_id) = Self::nbt_str(&nbt, NBT_OUTPUT) {
            Self::set_str(&mut nbt, NBT_OUTPUT, None);
            nbt.insert(NBT_COMPOST.into(), Tag::Int(0));
            nbt.insert(NBT_PROGRESS.into(), Tag::Int(0));
            nbt.insert(NBT_COLOR.into(), Tag::Int(0));
            Self::refresh_open_waila(&mut nbt);
            let _ = be.replace_data(host, nbt);
            Self::give_or_drop(host, level, pos, &out_id, 1);
            level.play_sound(
                host,
                "minecraft:entity.item.pickup",
                at,
                SoundSource::Blocks,
                0.7,
                1.0,
            );
            Self::sync_be(host, pos);
            return Some(InteractionResult::Success);
        }

        let held = click.stack.cloned();
        let held_id = held.as_ref().map(|s| s.item().id(host));
        let fluid_code = Self::nbt_i32(&nbt, NBT_FLUID) as u8;
        let fluid_amt =
            Self::nbt_i32(&nbt, NBT_FLUID_AMT).clamp(0, BARREL_MAX_CAPACITY as i32) as u16;
        let compost = Self::nbt_i32(&nbt, NBT_COMPOST).clamp(0, BARREL_MAX_CAPACITY as i32) as u16;

        let Some(hid) = held_id.as_deref() else {
            return Some(InteractionResult::Pass);
        };

        // 2. Bucket interactions (insert fluid, fluid mixing, or extract full fluid)
        if compost == 0 {
            if let Some((add_code, empty_ret)) = Self::bucket_fluid(hid) {
                if fluid_code == FLUID_EMPTY || fluid_amt == 0 {
                    nbt.insert(NBT_FLUID.into(), Tag::Int(add_code as i32));
                    nbt.insert(NBT_FLUID_AMT.into(), Tag::Int(BARREL_MAX_CAPACITY as i32));
                    nbt.insert(NBT_PROGRESS.into(), Tag::Int(0));
                    Self::refresh_open_waila(&mut nbt);
                    let _ = be.replace_data(host, nbt);
                    if !is_creative
                        && let Some(ek) = Self::lookup_item_key(host, empty_ret)
                    {
                        Self::set_player_hand(host, player, hand, ItemStack::new(ek, 1));
                    }
                    let snd = if add_code == FLUID_LAVA {
                        "minecraft:item.bucket.empty_lava"
                    } else {
                        "minecraft:item.bucket.empty"
                    };
                    level.play_sound(host, snd, at, SoundSource::Blocks, 0.9, 1.0);
                    Self::sync_be(host, pos);
                    return Some(InteractionResult::Success);
                } else if let Some((drain_amt, consumes_add, result_id)) = find_barrel_fluid_mixing(
                    fluid_code_to_id(fluid_code),
                    fluid_amt,
                    fluid_code_to_id(add_code),
                ) {
                    let rem = fluid_amt.saturating_sub(drain_amt);
                    nbt.insert(NBT_FLUID_AMT.into(), Tag::Int(rem as i32));
                    if rem == 0 {
                        nbt.insert(NBT_FLUID.into(), Tag::Int(FLUID_EMPTY as i32));
                    }
                    nbt.insert(NBT_PROGRESS.into(), Tag::Int(0));
                    Self::set_str(&mut nbt, NBT_OUTPUT, Some(result_id));
                    Self::refresh_open_waila(&mut nbt);
                    let _ = be.replace_data(host, nbt);
                    if consumes_add
                        && !is_creative
                        && let Some(ek) = Self::lookup_item_key(host, empty_ret)
                    {
                        Self::set_player_hand(host, player, hand, ItemStack::new(ek, 1));
                    }
                    level.play_sound(
                        host,
                        "minecraft:block.lava.extinguish",
                        at,
                        SoundSource::Blocks,
                        0.8,
                        1.0,
                    );
                    Self::sync_be(host, pos);
                    return Some(InteractionResult::Success);
                }
            } else if (hid == "minecraft:bucket" || hid == "exdeorum:porcelain_bucket")
                && fluid_amt == BARREL_MAX_CAPACITY
                && let Some(full_bucket) = Self::filled_bucket_for(hid, fluid_code)
            {
                nbt.insert(NBT_FLUID.into(), Tag::Int(FLUID_EMPTY as i32));
                nbt.insert(NBT_FLUID_AMT.into(), Tag::Int(0));
                nbt.insert(NBT_PROGRESS.into(), Tag::Int(0));
                Self::refresh_open_waila(&mut nbt);
                let _ = be.replace_data(host, nbt);
                if !is_creative
                    && let Some(fk) = Self::lookup_item_key(host, full_bucket)
                {
                    Self::set_player_hand(host, player, hand, ItemStack::new(fk, 1));
                }
                let snd = if fluid_code == FLUID_LAVA {
                    "minecraft:item.bucket.fill_lava"
                } else {
                    "minecraft:item.bucket.fill"
                };
                level.play_sound(host, snd, at, SoundSource::Blocks, 0.9, 1.0);
                Self::sync_be(host, pos);
                return Some(InteractionResult::Success);
            } else if cfg.allow_water_bottle_transfer && hid == "minecraft:potion" {
                if (fluid_code == FLUID_EMPTY || fluid_code == FLUID_WATER)
                    && fluid_amt + BARREL_WATER_BOTTLE_MB <= BARREL_MAX_CAPACITY
                {
                    nbt.insert(NBT_FLUID.into(), Tag::Int(FLUID_WATER as i32));
                    nbt.insert(
                        NBT_FLUID_AMT.into(),
                        Tag::Int((fluid_amt + BARREL_WATER_BOTTLE_MB) as i32),
                    );
                    Self::refresh_open_waila(&mut nbt);
                    let _ = be.replace_data(host, nbt);
                    if !is_creative
                        && let Some(gk) = Self::lookup_item_key(host, "minecraft:glass_bottle")
                    {
                        Self::set_player_hand(host, player, hand, ItemStack::new(gk, 1));
                    }
                    level.play_sound(
                        host,
                        "minecraft:item.bottle.empty",
                        at,
                        SoundSource::Blocks,
                        0.8,
                        1.0,
                    );
                    Self::sync_be(host, pos);
                    return Some(InteractionResult::Success);
                }
            } else if cfg.allow_water_bottle_transfer
                && hid == "minecraft:glass_bottle"
                && fluid_code == FLUID_WATER
                && fluid_amt >= BARREL_WATER_BOTTLE_MB
            {
                let rem = fluid_amt - BARREL_WATER_BOTTLE_MB;
                nbt.insert(NBT_FLUID_AMT.into(), Tag::Int(rem as i32));
                if rem == 0 {
                    nbt.insert(NBT_FLUID.into(), Tag::Int(FLUID_EMPTY as i32));
                }
                Self::refresh_open_waila(&mut nbt);
                let _ = be.replace_data(host, nbt);
                if !is_creative
                    && let Some(hs) = held.clone()
                {
                    Self::set_player_hand(host, player, hand, hs.shrink(1));
                }
                Self::give_or_drop(host, level, pos, "minecraft:potion", 1);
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
        }

        // 3. Barrel item mixing (e.g. water + dust -> clay, witch_water + sand -> soul_sand)
        if compost == 0
            && fluid_code != FLUID_EMPTY
            && let Some((drain_amt, result_id)) =
                find_barrel_mixing(fluid_code_to_id(fluid_code), fluid_amt, hid)
        {
            let rem = fluid_amt.saturating_sub(drain_amt);
            nbt.insert(NBT_FLUID_AMT.into(), Tag::Int(rem as i32));
            if rem == 0 {
                nbt.insert(NBT_FLUID.into(), Tag::Int(FLUID_EMPTY as i32));
            }
            nbt.insert(NBT_PROGRESS.into(), Tag::Int(0));
            Self::set_str(&mut nbt, NBT_OUTPUT, Some(result_id));
            Self::refresh_open_waila(&mut nbt);
            let _ = be.replace_data(host, nbt);
            if !is_creative
                && let Some(hs) = held
            {
                Self::set_player_hand(host, player, hand, hs.shrink(1));
            }
            level.play_sound(
                host,
                "minecraft:block.slime_block.place",
                at,
                SoundSource::Blocks,
                0.7,
                1.0,
            );
            Self::sync_be(host, pos);
            return Some(InteractionResult::Success);
        }

        // 4. Composting (when no fluid is present and compost < 1000)
        if fluid_amt == 0
            && compost < BARREL_MAX_CAPACITY
            && let Some(vol) = find_compost_volume(hid)
        {
            let new_compost = (compost + vol).min(BARREL_MAX_CAPACITY);
            let old_packed = Self::nbt_i32(&nbt, NBT_COLOR) as u32;
            let old_rgb = (
                ((old_packed >> 16) & 0xFF) as u8,
                ((old_packed >> 8) & 0xFF) as u8,
                (old_packed & 0xFF) as u8,
            );
            let item_rgb = compost_color_for_item(hid);
            let (r, g, b) = blend_compost_color(compost, new_compost, old_rgb, item_rgb);
            let packed = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
            nbt.insert(NBT_COMPOST.into(), Tag::Int(new_compost as i32));
            nbt.insert(NBT_COLOR.into(), Tag::Int(packed as i32));
            if new_compost >= BARREL_MAX_CAPACITY {
                nbt.insert(NBT_PROGRESS.into(), Tag::Int(0));
            }
            Self::refresh_open_waila(&mut nbt);
            let _ = be.replace_data(host, nbt);
            if !is_creative
                && let Some(hs) = held
            {
                Self::set_player_hand(host, player, hand, hs.shrink(1));
            }
            level.play_sound(
                host,
                "minecraft:block.composter.fill",
                at,
                SoundSource::Blocks,
                0.8,
                1.0,
            );
            Self::sync_be(host, pos);
            return Some(InteractionResult::Success);
        }

        Some(InteractionResult::Pass)
    }
}

#[mod_api::horizon_part]
impl BlockPart for BarrelPart {
    fn analog_output(&self, level: &dyn LevelHost, event: &mut AnalogOutputEvent) {
        let p3 = [event.pos.x, event.pos.y, event.pos.z];
        if let Some(nbt) = level.block_entity_data_at(p3) {
            event.output = if Self::nbt_str(&nbt, NBT_OUTPUT).is_some() {
                15
            } else {
                let c = Self::nbt_i32(&nbt, NBT_COMPOST);
                let f = Self::nbt_i32(&nbt, NBT_FLUID_AMT);
                ((c.max(f) * 15) / BARREL_MAX_CAPACITY as i32).clamp(0, 15)
            };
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
impl BlockEntityPart for BarrelPart {
    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let pos = event.pos;
        let dim = host.dimension();
        let Some(level) = host.level(dim) else {
            return;
        };
        let cfg = current_config();
        if Self::nbt_str(&event.entity.nbt, NBT_OUTPUT).is_some() {
            return;
        }

        let fluid_code = Self::nbt_i32(&event.entity.nbt, NBT_FLUID) as u8;
        let fluid_amt = Self::nbt_i32(&event.entity.nbt, NBT_FLUID_AMT)
            .clamp(0, BARREL_MAX_CAPACITY as i32) as u16;
        let compost = Self::nbt_i32(&event.entity.nbt, NBT_COMPOST)
            .clamp(0, BARREL_MAX_CAPACITY as i32) as u16;
        let progress = (Self::nbt_i32(&event.entity.nbt, NBT_PROGRESS) as f32) / 1000.0;
        let mut changed = false;

        // 1. Composting tick (1000 compost -> minecraft:dirt)
        if compost >= BARREL_MAX_CAPACITY {
            let next = progress + cfg.barrel_progress_step;
            if next >= 1.0 {
                event.entity.nbt.insert(NBT_COMPOST.into(), Tag::Int(0));
                event.entity.nbt.insert(NBT_PROGRESS.into(), Tag::Int(0));
                Self::set_str(&mut event.entity.nbt, NBT_OUTPUT, Some("minecraft:dirt"));
                changed = true;
            } else {
                event
                    .entity
                    .nbt
                    .insert(NBT_PROGRESS.into(), Tag::Int((next * 1000.0).round() as i32));
                if ((next * 20.0) as i32) != ((progress * 20.0) as i32) {
                    changed = true;
                }
            }
        }
        // 2. Wooden barrel + lava burning check (`300` ticks)
        else if fluid_code == FLUID_LAVA
            && fluid_amt > 0
            && Self::is_wooden_barrel(host, level, pos)
        {
            let next = progress + (1.0 / BARREL_BURN_TICKS);
            if next >= 1.0 {
                let _ = level.remove_block(host, pos, false);
                return;
            }
            event
                .entity
                .nbt
                .insert(NBT_PROGRESS.into(), Tag::Int((next * 1000.0).round() as i32));
            if ((next * 10.0) as i32) != ((progress * 10.0) as i32) {
                changed = true;
            }
        }
        // 3. Fluid transformation (e.g. water over mycelium -> witch_water in 1700 ticks)
        else if fluid_amt == BARREL_MAX_CAPACITY
            && let Some(below) = level.block(host, [pos[0], pos[1] - 1, pos[2]])
            && let Some((dur, color, result_fluid, _byps)) =
                find_fluid_transform(fluid_code_to_id(fluid_code), &below.id(host))
        {
            let next = progress + (1.0 / (dur.max(1) as f32));
            if next >= 1.0 {
                event
                    .entity
                    .nbt
                    .insert(NBT_FLUID.into(), Tag::Int(fluid_id_to_code(result_fluid) as i32));
                event.entity.nbt.insert(NBT_PROGRESS.into(), Tag::Int(0));
                event.entity.nbt.insert(NBT_COLOR.into(), Tag::Int(color as i32));
                changed = true;
            } else {
                event
                    .entity
                    .nbt
                    .insert(NBT_PROGRESS.into(), Tag::Int((next * 1000.0).round() as i32));
                if ((next * 16.0) as i32) != ((progress * 16.0) as i32) {
                    changed = true;
                }
            }
        }
        // 4. Rain water collection when barrel is open and exposed
        else if cfg.barrels_collect_rain_water
            && compost == 0
            && (fluid_code == FLUID_EMPTY || fluid_code == FLUID_WATER)
            && fluid_amt < BARREL_MAX_CAPACITY
            && (level.game_time(host).unwrap_or(0) % 20 == 0)
            && level.is_raining(host).unwrap_or(false)
            && level
                .can_see_sky(host, [pos[0], pos[1] + 1, pos[2]])
                .unwrap_or(false)
        {
            let next_amt = (fluid_amt + 10).min(BARREL_MAX_CAPACITY);
            event
                .entity
                .nbt
                .insert(NBT_FLUID.into(), Tag::Int(FLUID_WATER as i32));
            event
                .entity
                .nbt
                .insert(NBT_FLUID_AMT.into(), Tag::Int(next_amt as i32));
            changed = true;
        }

        if changed {
            Self::refresh_open_waila(&mut event.entity.nbt);
            Self::sync_be(host, pos);
        }
    }

    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        let mut tag = Compound::new();
        for key in [NBT_FLUID, NBT_FLUID_AMT, NBT_COMPOST, NBT_PROGRESS, NBT_COLOR] {
            tag.insert(key.into(), Tag::Int(Self::nbt_i32(&event.entity.nbt, key)));
        }
        let out = Self::nbt_str(&event.entity.nbt, NBT_OUTPUT).unwrap_or_default();
        tag.insert(NBT_OUTPUT.into(), Tag::String(out.as_str().into()));
        Some(tag)
    }

    fn block_entity_submit(
        &self,
        host: &dyn ClientHost,
        event: &mut BlockEntitySubmitEvent<'_>,
    ) {
        let nbt = &event.entity.nbt;
        let output_id = Self::nbt_str(nbt, NBT_OUTPUT);
        let fluid_code = Self::nbt_i32(nbt, NBT_FLUID) as u8;
        let fluid_amt =
            Self::nbt_i32(nbt, NBT_FLUID_AMT).clamp(0, BARREL_MAX_CAPACITY as i32) as u16;
        let compost = Self::nbt_i32(nbt, NBT_COMPOST).clamp(0, BARREL_MAX_CAPACITY as i32) as u16;

        // 1. Finished output block inside barrel.
        if let Some(out) = output_id.as_deref() {
            let y_top = barrel_fill_y_top(BARREL_MAX_CAPACITY);
            let h = y_top - BARREL_FLUID_BOTTOM;
            let drawn = if let Some(bkey) = host.block_key(out) {
                event.draw.push();
                event
                    .draw
                    .translate([INNER_MIN_XZ, BARREL_FLUID_BOTTOM, INNER_MIN_XZ]);
                event.draw.scale([INNER_SIZE_XZ, h, INNER_SIZE_XZ]);
                let ok = event.draw.block(bkey, &[]);
                event.draw.pop();
                ok
            } else {
                false
            };
            if !drawn
                && let Some(ikey) = Self::lookup_item_key(host, out)
                && let Some(stack) = ItemStack::new(ikey, 1)
            {
                event.draw.push();
                event
                    .draw
                    .translate([0.5, BARREL_FLUID_BOTTOM + h * 0.5, 0.5]);
                event.draw.scale([INNER_SIZE_XZ, h, INNER_SIZE_XZ]);
                let _ = event
                    .draw
                    .item(&stack, ItemDisplayContext::Fixed, None, 0);
                event.draw.pop();
            }
            event.draw.keep();
            return;
        }

        // 2. Fluid box / authentic sprite strictly inside `[2..14, 1..14, 2..14]`.
        if fluid_amt > 0 && fluid_code != FLUID_EMPTY {
            let progress = (Self::nbt_i32(nbt, NBT_PROGRESS) as f32 / 1000.0).clamp(0.0, 1.0);
            let y_top = barrel_fill_y_top(fluid_amt);
            if fluid_code == FLUID_WITCH_WATER {
                let x0 = INNER_MIN_XZ;
                let x1 = INNER_MAX_XZ;
                let z0 = INNER_MIN_XZ;
                let z1 = INNER_MAX_XZ;
                let drawn = event.draw.quad(
                    "exdeorum:block/witch_water_still",
                    [[x0, y_top, z0], [x0, y_top, z1], [x1, y_top, z1], [x1, y_top, z0]],
                    [2.0, 2.0, 14.0, 14.0],
                    0xFF_FFFF,
                );
                if drawn {
                    event.draw.keep();
                    return;
                }
            }
            let render_fluid = match fluid_code {
                FLUID_LAVA => "minecraft:lava",
                _ => "minecraft:water",
            };
            let argb = match fluid_code {
                FLUID_WATER if progress > 0.0 => {
                    let target = Self::nbt_i32(nbt, NBT_COLOR) as u32;
                    let (tr, tg, tb) = if target != 0 {
                        (((target >> 16) & 0xFF) as f32, ((target >> 8) & 0xFF) as f32, (target & 0xFF) as f32)
                    } else {
                        (107.0, 43.0, 140.0)
                    };
                    let r = (63.0 + (tr - 63.0) * progress).round().clamp(0.0, 255.0) as u32;
                    let g = (118.0 + (tg - 118.0) * progress).round().clamp(0.0, 255.0) as u32;
                    let b = (228.0 + (tb - 228.0) * progress).round().clamp(0.0, 255.0) as u32;
                    0xFF00_0000 | (r << 16) | (g << 8) | b
                }
                FLUID_WATER => 0xFF3F_76E4,
                FLUID_WITCH_WATER => 0xFF6B_2B8C,
                _ => 0xFFFF_FFFF,
            };
            if let Some(fkey) = host.fluid_key(render_fluid) {
                let stack = FluidStack::new(fkey, u32::from(fluid_amt));
                let mut opts = FluidBoxOptions::new(false, 0.0);
                opts.argb = Some(argb);
                let _ = event.draw.fluid_box(
                    &stack,
                    [
                        INNER_MIN_XZ,
                        BARREL_FLUID_BOTTOM,
                        INNER_MIN_XZ,
                        INNER_MAX_XZ,
                        y_top,
                        INNER_MAX_XZ,
                    ],
                    opts,
                );
            }
        }
        // 3. Composting mass inside barrel (`BarrelRenderer.java` 1:1 parity):
        //    renders tinted `exdeorum:block/compost_dirt` rising as compost fills 0..1000
        //    and smoothly lerps from the blended compost RGB toward dirt `(238, 169, 109)`.
        else if compost > 0 {
            let y_top = barrel_fill_y_top(compost);
            let progress = (Self::nbt_i32(nbt, NBT_PROGRESS) as f32 / 1000.0).clamp(0.0, 1.0);
            let packed = Self::nbt_i32(nbt, NBT_COLOR) as u32;
            let (base_r, base_g, base_b) = if packed != 0 {
                (
                    ((packed >> 16) & 0xFF) as f32,
                    ((packed >> 8) & 0xFF) as f32,
                    (packed & 0xFF) as f32,
                )
            } else {
                (78.0, 122.0, 46.0)
            };
            let r = (base_r + (238.0 - base_r) * progress).round().clamp(0.0, 255.0) as u32;
            let g = (base_g + (169.0 - base_g) * progress).round().clamp(0.0, 255.0) as u32;
            let b = (base_b + (109.0 - base_b) * progress).round().clamp(0.0, 255.0) as u32;
            let tint = (r << 16) | (g << 8) | b;
            let x0 = INNER_MIN_XZ;
            let x1 = INNER_MAX_XZ;
            let z0 = INNER_MIN_XZ;
            let z1 = INNER_MAX_XZ;
            let drawn = event.draw.quad(
                "exdeorum:block/compost_dirt",
                [[x0, y_top, z0], [x0, y_top, z1], [x1, y_top, z1], [x1, y_top, z0]],
                [2.0, 2.0, 14.0, 14.0],
                tint,
            );
            if !drawn {
                let h = (y_top - BARREL_FLUID_BOTTOM).max(0.03);
                if let Some(bkey) = host.block_key("minecraft:coarse_dirt") {
                    event.draw.push();
                    event
                        .draw
                        .translate([INNER_MIN_XZ, BARREL_FLUID_BOTTOM, INNER_MIN_XZ]);
                    event.draw.scale([INNER_SIZE_XZ, h, INNER_SIZE_XZ]);
                    let _ = event.draw.block(bkey, &[]);
                    event.draw.pop();
                }
            }
        }

        event.draw.keep();
    }
}
