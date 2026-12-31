//! Manual & Compressed Sieve block/block-entity part (`SieveLogic.java` 1:1 parity).

use mod_api::{
    AnalogOutputEvent, BlockClick, BlockEntityPart, BlockEntitySubmitEvent,
    BlockEntityUpdateTagEvent, BlockPart, ClientHost, Compound, GameMode, Hand, Host,
    InteractionResult, ItemDisplayContext, ItemKey, ItemStack, LevelHost, LevelRef, PlayerRef,
    ServerHost, SoundSource, Tag, UseItemOnEvent, UseWithoutItemEvent,
};

use crate::catalog::{is_compressed_sieve_path, is_mesh_id};
use crate::current_config;
use crate::rules::{
    COMPRESSED_SIEVE_INTERVAL, EFFICIENCY_PER_LEVEL, Rng, SIEVE_INTERVAL, has_sieve_recipes,
    parse_enchant_level_from_debug, roll_sieve_drops,
};

pub const NBT_MESH: &str = "ex_mesh";
const NBT_CONTENTS: &str = "ex_contents";
const NBT_PROGRESS: &str = "ex_progress"; // 0..=1000
const NBT_LAST_TICK: &str = "ex_last_tick";

// Inner hollow cavity of `template_sieve.json` is `[1..15, 11..16, 1..15]`.
// Inset strictly prevents Z-fighting on all GPUs.
const INNER_MIN_XZ: f32 = 0.064;
const INNER_MAX_XZ: f32 = 0.936;
const INNER_SIZE_XZ: f32 = INNER_MAX_XZ - INNER_MIN_XZ;
const MESH_Y: f32 = 0.705;
const CONTENTS_BASE_Y: f32 = 0.72;
const CONTENTS_MAX_H: f32 = 0.255;
const CONTENTS_MIN_H: f32 = 0.03;

pub struct SievePart;

impl SievePart {
    pub fn nbt_str(nbt: &Compound, key: &str) -> Option<String> {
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

    fn is_compressed_block(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> bool {
        level
            .block(host, pos)
            .map(|b| {
                let id = b.id(host);
                id.strip_prefix("exdeorum:")
                    .is_some_and(is_compressed_sieve_path)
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

    fn spawn_drop(
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        item_id: &str,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        if let Some(key) = Self::lookup_item_key(host, item_id)
            && let Some(stack) = ItemStack::new(key, count)
        {
            let _ = level.pop_resource(host, pos, stack);
        }
    }

    fn sync_be(host: &mut dyn ServerHost, pos: [i32; 3]) {
        #[cfg(not(test))]
        host.block_entity_sync(pos);
        #[cfg(test)]
        let _ = (host, pos);
    }

    fn refresh_open_waila(nbt: &mut Compound) {
        let mut lines = Vec::new();
        let mut bars = Vec::new();

        if let Some(mesh) = Self::nbt_str(nbt, NBT_MESH)
            && !mesh.is_empty()
        {
            lines.push(format!("Mesh: {}", crate::waila::humanize_id(&mesh)));
        }
        if let Some(contents) = Self::nbt_str(nbt, NBT_CONTENTS)
            && !contents.is_empty()
        {
            lines.push(format!("Sieving: {}", crate::waila::humanize_id(&contents)));
        }
        let progress = Self::nbt_i32(nbt, NBT_PROGRESS).clamp(0, 1000);
        if progress > 0 {
            let pct = ((progress * 100) / 1000).clamp(0, 100);
            bars.push(crate::waila::make_bar(
                format!("Sifting: {pct}%"),
                progress,
                1000,
                "#4CAF50",
            ));
        }

        crate::waila::apply_open_waila(nbt, lines, bars);
    }

    fn mesh_enchant_levels(host: &dyn Host, stack: Option<&ItemStack>) -> (u32, u32) {
        let Some(s) = stack else {
            return (0, 0);
        };
        let dbg = format!("{:?}", s.to_nbt(host));
        (
            parse_enchant_level_from_debug(&dbg, "minecraft:efficiency"),
            parse_enchant_level_from_debug(&dbg, "minecraft:fortune"),
        )
    }

    fn sift_one_sieve(
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        compressed: bool,
        now_tick: u64,
        seed: u64,
    ) -> bool {
        let Some(be) = host.block_entity(level, pos) else {
            return false;
        };
        let cfg = current_config();
        let mut nbt = be.data(host).unwrap_or_default();
        let Some(mesh) = Self::nbt_str(&nbt, NBT_MESH) else {
            return false;
        };
        let Some(contents) = Self::nbt_str(&nbt, NBT_CONTENTS) else {
            return false;
        };
        let last_tick = Self::nbt_i32(&nbt, NBT_LAST_TICK) as u64;
        if now_tick < last_tick.saturating_add(cfg.sieve_interval) {
            return false;
        }

        let mesh_stack = be.item_slot(host, 0).ok().flatten();
        let (eff_lvl, fortune_lvl) = Self::mesh_enchant_levels(host, mesh_stack.as_ref());
        let step = if compressed {
            COMPRESSED_SIEVE_INTERVAL
        } else {
            SIEVE_INTERVAL
        };
        let delta = step * (1.0 + eff_lvl as f32 * EFFICIENCY_PER_LEVEL);
        let prev = (Self::nbt_i32(&nbt, NBT_PROGRESS) as f32) / 1000.0;
        let next = prev + delta;

        nbt.insert(NBT_LAST_TICK.into(), Tag::Int(now_tick as i32));
        if next >= 0.99999 {
            let mut rng = Rng::new(
                seed ^ (pos[0] as u64).wrapping_mul(31) ^ (pos[2] as u64).wrapping_mul(997),
            );
            let drops = roll_sieve_drops(
                &mesh,
                &contents,
                compressed,
                fortune_lvl,
                cfg.limit_moss_sieve_drops,
                &mut rng,
            );
            for (drop_id, amount) in drops {
                Self::spawn_drop(host, level, pos, drop_id, amount);
            }
            Self::set_str(&mut nbt, NBT_CONTENTS, None);
            nbt.insert(NBT_PROGRESS.into(), Tag::Int(0));
            Self::refresh_open_waila(&mut nbt);
            let _ = be.replace_data(host, nbt);
            Self::sync_be(host, pos);
            true
        } else {
            nbt.insert(
                NBT_PROGRESS.into(),
                Tag::Int((next * 1000.0).round() as i32),
            );
            Self::refresh_open_waila(&mut nbt);
            let _ = be.replace_data(host, nbt);
            Self::sync_be(host, pos);
            true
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
        let sneaking = player.entity().is_shift_key_down(host).unwrap_or(false);
        let compressed = Self::is_compressed_block(host, level, pos);
        let be = host.block_entity(level, pos)?;
        let cfg = current_config();

        let mut nbt = be.data(host).unwrap_or_default();
        let mesh_now = Self::nbt_str(&nbt, NBT_MESH);
        let contents_now = Self::nbt_str(&nbt, NBT_CONTENTS);
        let held = click.stack.cloned();
        let held_id = held.as_ref().map(|s| s.item().id(host));
        let at = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.8, pos[2] as f64 + 0.5];

        // 1. No mesh installed yet -> try installing held mesh.
        if mesh_now.is_none() {
            if let Some(ref hid) = held_id
                && is_mesh_id(hid)
                && let Some(hs) = held.clone()
            {
                let mut single = hs.clone();
                let _ = single.set_count(1);
                let seal = host.transaction_open();
                if let Some(tx) = host.transaction_current() {
                    let _ = be.set_item_slot(host, &tx, 0, Some(single));
                    host.transaction_close(&seal, true);
                } else {
                    host.transaction_close(&seal, false);
                }
                Self::set_str(&mut nbt, NBT_MESH, Some(hid));
                Self::set_str(&mut nbt, NBT_CONTENTS, None);
                nbt.insert(NBT_PROGRESS.into(), Tag::Int(0));
                Self::refresh_open_waila(&mut nbt);
                let _ = be.replace_data(host, nbt);
                if !is_creative {
                    Self::set_player_hand(host, player, hand, hs.shrink(1));
                }
                level.play_sound(
                    host,
                    "minecraft:block.wood.place",
                    at,
                    SoundSource::Blocks,
                    0.7,
                    1.1,
                );
                Self::sync_be(host, pos);
                return Some(InteractionResult::Success);
            }
            return Some(InteractionResult::Pass);
        }

        let mesh_id = mesh_now.unwrap();

        // 2. Empty hand + shift removes installed mesh (drops item).
        if sneaking && held.is_none() && contents_now.is_none() {
            let stored_mesh = be.item_slot(host, 0).ok().flatten();
            let seal = host.transaction_open();
            if let Some(tx) = host.transaction_current() {
                let _ = be.set_item_slot(host, &tx, 0, None);
                host.transaction_close(&seal, true);
            } else {
                host.transaction_close(&seal, false);
            }
            Self::set_str(&mut nbt, NBT_MESH, None);
            Self::set_str(&mut nbt, NBT_CONTENTS, None);
            nbt.insert(NBT_PROGRESS.into(), Tag::Int(0));
            Self::refresh_open_waila(&mut nbt);
            let _ = be.replace_data(host, nbt);
            if let Some(ms) = stored_mesh {
                let _ = level.pop_resource(host, pos, ms);
            } else {
                Self::spawn_drop(host, level, pos, &mesh_id, 1);
            }
            level.play_sound(
                host,
                "minecraft:block.item_frame.remove_item",
                at,
                SoundSource::Blocks,
                0.7,
                1.0,
            );
            Self::sync_be(host, pos);
            return Some(InteractionResult::Success);
        }

        // 3. Empty sieve contents -> try inserting siftable block into clicked sieve first,
        //    then matching neighbors in range. Track remaining count explicitly because
        //    `ItemStack::set_count(0)` is rejected by Horizon (count must be >= 1).
        if contents_now.is_none() {
            if let Some(ref hid) = held_id
                && has_sieve_recipes(&mesh_id, hid, compressed)
                && let Some(mut remaining) = held.clone()
            {
                let range = if (compressed && cfg.simultaneous_compressed_sieve_usage)
                    || (!compressed && cfg.simultaneous_sieve_usage)
                {
                    cfg.simultaneous_sieve_range
                } else {
                    0
                };
                let mut available = remaining.count();
                let mut targets = Vec::with_capacity(((2 * range + 1) * (2 * range + 1)) as usize);
                targets.push(pos);
                for dx in -range..=range {
                    for dz in -range..=range {
                        if dx == 0 && dz == 0 {
                            continue;
                        }
                        targets.push([pos[0] + dx, pos[1], pos[2] + dz]);
                    }
                }
                let mut inserted = 0u32;
                for npos in targets {
                    if !is_creative && available == 0 {
                        break;
                    }
                    if Self::is_compressed_block(host, level, npos) != compressed {
                        continue;
                    }
                    let Some(nbe) = host.block_entity(level, npos) else {
                        continue;
                    };
                    let mut nnbt = nbe.data(host).unwrap_or_default();
                    if Self::nbt_str(&nnbt, NBT_MESH).as_deref() != Some(mesh_id.as_str())
                        || Self::nbt_str(&nnbt, NBT_CONTENTS).is_some()
                    {
                        continue;
                    }
                    Self::set_str(&mut nnbt, NBT_CONTENTS, Some(hid));
                    nnbt.insert(NBT_PROGRESS.into(), Tag::Int(0));
                    Self::refresh_open_waila(&mut nnbt);
                    let _ = nbe.replace_data(host, nnbt);
                    Self::sync_be(host, npos);
                    inserted += 1;
                    if !is_creative {
                        available = available.saturating_sub(1);
                    }
                }
                if inserted > 0 {
                    if !is_creative {
                        let out = if available == 0 {
                            None
                        } else {
                            let _ = remaining.set_count(available);
                            Some(remaining)
                        };
                        Self::set_player_hand(host, player, hand, out);
                    }
                    level.play_sound(
                        host,
                        "minecraft:block.gravel.place",
                        at,
                        SoundSource::Blocks,
                        0.7,
                        1.0,
                    );
                    return Some(InteractionResult::Success);
                }
            }
            return Some(InteractionResult::Pass);
        }

        // 4. Contents present -> sift self + matching neighboring sieves!
        let now_tick = level.game_time(host).unwrap_or(0).max(0) as u64;
        let seed = now_tick.wrapping_mul(0x9E37_79B9) ^ (click.player as u64);
        let range = if (compressed && cfg.simultaneous_compressed_sieve_usage)
            || (!compressed && cfg.simultaneous_sieve_usage)
        {
            cfg.simultaneous_sieve_range
        } else {
            0
        };
        let mut sifted_any = false;
        for dx in -range..=range {
            for dz in -range..=range {
                let npos = [pos[0] + dx, pos[1], pos[2] + dz];
                if Self::is_compressed_block(host, level, npos) != compressed {
                    continue;
                }
                let Some(nbe) = host.block_entity(level, npos) else {
                    continue;
                };
                let nnbt = nbe.data(host).unwrap_or_default();
                if Self::nbt_str(&nnbt, NBT_MESH).as_deref() != Some(mesh_id.as_str())
                    || Self::nbt_str(&nnbt, NBT_CONTENTS).is_none()
                {
                    continue;
                }
                if Self::sift_one_sieve(host, level, npos, compressed, now_tick, seed) {
                    sifted_any = true;
                }
            }
        }
        if sifted_any {
            level.play_sound(
                host,
                "minecraft:block.sand.break",
                at,
                SoundSource::Blocks,
                0.5,
                1.15,
            );
            return Some(InteractionResult::Success);
        }
        Some(InteractionResult::Consume)
    }
}

#[mod_api::horizon_part]
impl BlockPart for SievePart {
    fn analog_output(&self, level: &dyn LevelHost, event: &mut AnalogOutputEvent) {
        let p3 = [event.pos.x, event.pos.y, event.pos.z];
        if let Some(nbt) = level.block_entity_data_at(p3) {
            let p = Self::nbt_i32(&nbt, NBT_PROGRESS);
            event.output = if Self::nbt_str(&nbt, NBT_CONTENTS).is_some() {
                ((p * 15) / 1000).clamp(1, 15)
            } else {
                0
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
impl BlockEntityPart for SievePart {
    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        let mut tag = Compound::new();
        let mesh = Self::nbt_str(&event.entity.nbt, NBT_MESH).unwrap_or_default();
        let contents = Self::nbt_str(&event.entity.nbt, NBT_CONTENTS).unwrap_or_default();
        let progress = Self::nbt_i32(&event.entity.nbt, NBT_PROGRESS);
        tag.insert(NBT_MESH.into(), Tag::String(mesh.as_str().into()));
        tag.insert(NBT_CONTENTS.into(), Tag::String(contents.as_str().into()));
        tag.insert(NBT_PROGRESS.into(), Tag::Int(progress));
        Some(tag)
    }

    fn block_entity_submit(
        &self,
        host: &dyn ClientHost,
        event: &mut BlockEntitySubmitEvent<'_>,
    ) {
        let nbt = &event.entity.nbt;
        let mesh_id = Self::nbt_str(nbt, NBT_MESH);
        let contents_id = Self::nbt_str(nbt, NBT_CONTENTS);
        let progress = (Self::nbt_i32(nbt, NBT_PROGRESS) as f32 / 1000.0).clamp(0.0, 1.0);

        // 1. Render authentic woven mesh texture (`exdeorum:item/mesh/<tier>_mesh`)
        //    strictly inside the hollow sieve frame (top + bottom faces so it is visible from below too).
        if let Some(mid) = mesh_id.as_deref() {
            let short = mid.strip_prefix("exdeorum:").unwrap_or(mid);
            let sprite = format!("exdeorum:item/mesh/{short}");
            let x0 = INNER_MIN_XZ;
            let x1 = INNER_MAX_XZ;
            let z0 = INNER_MIN_XZ;
            let z1 = INNER_MAX_XZ;
            let y_top = MESH_Y + 0.004;
            let y_bot = MESH_Y - 0.004;
            let drawn_top = event.draw.quad(
                &sprite,
                [[x0, y_top, z0], [x0, y_top, z1], [x1, y_top, z1], [x1, y_top, z0]],
                [0.0, 0.0, 16.0, 16.0],
                0xFF_FFFF,
            );
            let _ = event.draw.quad(
                &sprite,
                [[x0, y_bot, z1], [x0, y_bot, z0], [x1, y_bot, z0], [x1, y_bot, z1]],
                [0.0, 0.0, 16.0, 16.0],
                0xFF_FFFF,
            );
            if !drawn_top
                && let Some(ikey) = Self::lookup_item_key(host, mid)
                && let Some(stack) = ItemStack::new(ikey, 1)
            {
                event.draw.push();
                event.draw.translate([0.5, MESH_Y, 0.5]);
                event.draw.rotate_about([1.0, 0.0, 0.0], 90.0, [0.0, 0.0, 0.0]);
                event
                    .draw
                    .scale([INNER_SIZE_XZ * 0.98, INNER_SIZE_XZ * 0.98, 0.08]);
                let _ = event
                    .draw
                    .item(&stack, ItemDisplayContext::Fixed, None, 0);
                event.draw.pop();
            }
        }

        // 2. Render siftable block shrinking downward as progress approaches 100%.
        if let Some(cid) = contents_id.as_deref() {
            let h = CONTENTS_MAX_H - progress * (CONTENTS_MAX_H - CONTENTS_MIN_H);
            let drawn = if let Some(bkey) = host.block_key(cid) {
                event.draw.push();
                event
                    .draw
                    .translate([INNER_MIN_XZ, CONTENTS_BASE_Y, INNER_MIN_XZ]);
                event.draw.scale([INNER_SIZE_XZ, h, INNER_SIZE_XZ]);
                let ok = event.draw.block(bkey, &[]);
                event.draw.pop();
                ok
            } else {
                false
            };
            if !drawn
                && let Some(ikey) = Self::lookup_item_key(host, cid)
                && let Some(stack) = ItemStack::new(ikey, 1)
            {
                event.draw.push();
                event.draw.translate([0.5, CONTENTS_BASE_Y + h * 0.5, 0.5]);
                event
                    .draw
                    .scale([INNER_SIZE_XZ * 0.9, h, INNER_SIZE_XZ * 0.9]);
                let _ = event
                    .draw
                    .item(&stack, ItemDisplayContext::Fixed, None, 0);
                event.draw.pop();
            }
        }

        event.draw.keep();
    }
}
