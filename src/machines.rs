//! Mechanical Hammer, Mechanical Sieve, Infested Leaves, and End Cake parts.

use mod_api::{
    AnalogOutputEvent, BlockClick, BlockEntityPart, BlockEntitySubmitEvent,
    BlockEntityTickEvent, BlockEntityTickPostEvent, BlockEntityTicksEvent,
    BlockEntityUpdateTagEvent, BlockPart, BlockUpdateFlags, ClientHost, Compound, Direction,
    ENERGY, Flow, GameMode, Host, HostTransaction, ITEMS, InteractionResult, ItemDisplayContext,
    ItemKey, ItemStack, LevelHost, MenuButtonEvent, MenuQuickMoveEvent, Screen, ScreenClickEvent,
    ScreenDrawEvent, ScreenEvent, ScreenTooltipEvent, ServerHost, SoundSource, Tag,
    UseItemOnEvent, UseWithoutItemEvent, move_resources,
};

use crate::catalog::{is_compressed_hammer_id, is_hammer_id, is_mesh_id};
use crate::current_config;
use crate::rules::{
    EFFICIENCY_PER_LEVEL, INFESTED_MAX_PROGRESS, INFESTED_PROGRESS_INTERVAL,
    INFESTED_SPREAD_INTERVAL, INFESTED_SPREAD_THRESHOLD, MECH_HAMMER_PROGRESS_INTERVAL,
    MECH_HAMMER_SLOTS, MECH_HAMMER_TOTAL_PROGRESS, MECH_SIEVE_SLOTS, MECHANICAL_SIEVE_INTERVAL,
    Rng, find_compressed_hammer_recipe, find_hammer_recipe, has_sieve_recipes,
    parse_enchant_level_from_debug, redstone_allows, roll_amount, roll_sieve_drops,
};

const DATA_ENERGY: usize = 0;
const DATA_MAX_ENERGY: usize = 1;
const DATA_PROGRESS: usize = 2;
const DATA_MAX_PROGRESS: usize = 3;
const DATA_REDSTONE_MODE: usize = 4;
const DATA_EXPORT_READY: usize = 5;
const DATA_LEN: usize = 6;
const BTN_REDSTONE_MODE: i32 = 0;

fn redstone_mode_label(mode: i32) -> (&'static str, &'static str, u32) {
    match mode {
        1 => ("LO", "Low (runs without signal)", 0xFFEF_6C00),
        2 => ("HI", "High (requires signal)", 0xFFC6_2828),
        _ => ("IGN", "Ignore (always on)", 0xFF2E_7D32),
    }
}

fn draw_redstone_button(event: &mut ScreenDrawEvent<'_>, bx: f32, by: f32, bw: f32, bh: f32) {
    let mode = event.data.get(DATA_REDSTONE_MODE).copied().unwrap_or(0);
    let (short, _, color) = redstone_mode_label(mode);
    event.draw.fill([bx, by, bw, bh], 0xFF37_3737);
    event.draw.fill([bx + 1.0, by + 1.0, bw - 2.0, bh - 2.0], color);
    event.draw.text(short, [bx + 3.0, by + 2.0], 0xFFFF_FFFF, false);
}

fn cycle_redstone_mode(entity: &mut mod_api::ModBlockEntityView<'_>, _host: &mut dyn ServerHost) {
    if entity.data.len() < DATA_LEN {
        entity.data.resize(DATA_LEN, 0);
    }
    entity.data[DATA_REDSTONE_MODE] = (entity.data[DATA_REDSTONE_MODE] + 1) % 3;
}

const NBT_ENERGY: &str = "energy";
const NBT_PROGRESS: &str = "ex_progress";
const NBT_SPREAD_TIMER: &str = "ex_spread_timer";

fn read_nbt_energy(nbt: &Compound) -> i32 {
    match nbt.get(&NBT_ENERGY.into()) {
        Some(Tag::Int(n)) => (*n).max(0),
        _ => 0,
    }
}

fn write_nbt_energy(nbt: &mut Compound, amount: i32) {
    nbt.insert(NBT_ENERGY.into(), Tag::Int(amount.max(0)));
}

fn is_redstone_powered(host: &mut dyn ServerHost, pos: [i32; 3]) -> bool {
    let dim = host.dimension();
    host.level(dim)
        .map(|level| level.has_neighbor_signal(host, pos))
        .unwrap_or(false)
}

fn set_hammer_running(host: &mut dyn ServerHost, pos: [i32; 3], running: bool) {
    let dim = host.dimension();
    let Some(level) = host.level(dim) else {
        return;
    };
    let Some(cur_state) = level.block_state(host, pos) else {
        return;
    };
    let run_str = if running { "true" } else { "false" };
    let other_str = if running { "false" } else { "true" };
    for facing in ["north", "south", "west", "east"] {
        let same_spec = format!("exdeorum:mechanical_hammer[facing={facing},running={run_str}]");
        if host.block_state_id(&same_spec) == Some(cur_state) {
            return;
        }
        let other_spec = format!("exdeorum:mechanical_hammer[facing={facing},running={other_str}]");
        if host.block_state_id(&other_spec) == Some(cur_state) {
            if let Some(target) = host.block_state_id(&same_spec) {
                let _ = level.set_block(host, pos, target, BlockUpdateFlags::CLIENTS);
            }
            return;
        }
    }
}

fn ensure_data(data: &mut Vec<i32>) {
    if data.len() < DATA_LEN {
        data.resize(DATA_LEN, 0);
    }
}

fn ensure_items(items: &mut Vec<Option<ItemStack>>, min_len: usize) {
    if items.len() < min_len {
        items.resize(min_len, None);
    }
}

fn enchant_level(host: &dyn Host, stack: Option<&ItemStack>, id: &str) -> u32 {
    let Some(s) = stack else {
        return 0;
    };
    let dbg = format!("{:?}", s.to_nbt(host));
    parse_enchant_level_from_debug(&dbg, id)
}

fn insert_stack_into_range(
    host: &dyn Host,
    items: &mut [Option<ItemStack>],
    start: usize,
    item_id: &str,
    mut count: u32,
) -> bool {
    if count == 0 {
        return true;
    }
    let Ok(ident) = mod_api::Identifier::parse(item_id) else {
        return false;
    };
    let Some(key): Option<ItemKey> = host.item_key(&ident) else {
        return false;
    };
    for slot in items.iter_mut().skip(start) {
        if count == 0 {
            break;
        }
        if let Some(existing) = slot.as_mut()
            && existing.item().id(host) == item_id
            && existing.count() < 64
        {
            let room = 64 - existing.count();
            let add = room.min(count);
            let _ = existing.set_count(existing.count() + add);
            count -= add;
        }
    }
    for slot in items.iter_mut().skip(start) {
        if count == 0 {
            break;
        }
        if slot.is_none() {
            let add = count.min(64);
            if let Some(st) = ItemStack::new(key, add) {
                *slot = Some(st);
                count -= add;
            } else {
                break;
            }
        }
    }
    count == 0
}

fn sync_and_pull_energy(host: &mut dyn ServerHost, entity: mod_api::BlockEntityRef, max_energy: u32) {
    let Some(pos) = entity.position(host) else {
        return;
    };
    let Some(level) = entity.level(host) else {
        return;
    };
    let mut data = entity.data_slots(host).unwrap_or_default();
    ensure_data(&mut data);

    // `nbt["energy"]` (exposed via the `ENERGY` capability) is the single source of truth.
    let self_cap = level.capability(host, &ENERGY, pos, None);
    let mut cur = self_cap
        .as_ref()
        .map(|cap| cap.amount(host).min(max_energy))
        .unwrap_or(0);

    let room = max_energy.saturating_sub(cur);
    if room > 0 {
        let offsets = [
            ([0, -1, 0], Direction::Up),
            ([0, 1, 0], Direction::Down),
            ([0, 0, -1], Direction::South),
            ([0, 0, 1], Direction::North),
            ([-1, 0, 0], Direction::East),
            ([1, 0, 0], Direction::West),
        ];
        for (off, src_face) in offsets {
            let room_now = max_energy.saturating_sub(cur);
            if room_now == 0 {
                break;
            }
            let npos = [pos[0] + off[0], pos[1] + off[1], pos[2] + off[2]];
            if let Some(src) = level.capability(host, &ENERGY, npos, Some(src_face)) {
                let want = room_now.min(4_000);
                let pulled = host
                    .transaction(|host, tx| Ok::<u32, ()>(src.extract(host, tx, want)))
                    .unwrap_or(0);
                if pulled > 0 {
                    if let Some(dst) = self_cap.as_ref() {
                        let stored = host
                            .transaction(|host, tx| Ok::<u32, ()>(dst.insert(host, tx, pulled)))
                            .unwrap_or(0);
                        cur = cur.saturating_add(stored).min(max_energy);
                    } else {
                        cur = cur.saturating_add(pulled).min(max_energy);
                    }
                }
            }
        }
    }

    if cur as i32 != data[DATA_ENERGY] {
        data[DATA_ENERGY] = cur as i32;
        let _ = entity.set_data_slots(host, data);
    }
}

fn export_down(host: &mut dyn ServerHost, entity: mod_api::BlockEntityRef) {
    let Some(pos) = entity.position(host) else {
        return;
    };
    let data = entity.data_slots(host).unwrap_or_default();
    if data.get(DATA_EXPORT_READY).copied().unwrap_or(0) == 0 {
        return;
    }
    let Some(level) = entity.level(host) else {
        return;
    };
    let below = [pos[0], pos[1] - 1, pos[2]];
    let from = level.capability(host, &ITEMS, pos, Some(Direction::Down));
    let to = level.capability(host, &ITEMS, below, Some(Direction::Up));
    if let (Some(from_cap), Some(to_cap)) = (from, to) {
        let _ = host.transaction(|host, tx| {
            move_resources(host, &from_cap, &to_cap, |_| true, 64, tx)
        });
    }
}

// ===========================================================================
// Mechanical Hammer (9-slot container transport; 3 active slots: 0 in, 1 hammer, 2 out)
// ===========================================================================

pub struct MechanicalHammerPart;

#[mod_api::horizon_part]
impl BlockPart for MechanicalHammerPart {
    fn analog_output(&self, level: &dyn LevelHost, event: &mut AnalogOutputEvent) {
        let p3 = [event.pos.x, event.pos.y, event.pos.z];
        if let Some(nbt) = level.block_entity_data_at(p3) {
            let p = match nbt.get(&NBT_PROGRESS.into()) {
                Some(Tag::Int(n)) => *n,
                _ => 0,
            };
            event.output =
                ((p.max(0) as i64 * 15) / MECH_HAMMER_TOTAL_PROGRESS as i64).clamp(0, 15) as i32;
        }
    }

    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let player = host.player(event.click.player)?;
        let level = player.level(host)?;
        let be = host.block_entity(level, event.click.pos)?;
        let _ = player.open_menu(host, be);
        Some(InteractionResult::Consume)
    }

    fn use_item_on(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseItemOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let player = host.player(event.click.player)?;
        let level = player.level(host)?;
        let be = host.block_entity(level, event.click.pos)?;
        let _ = player.open_menu(host, be);
        Some(InteractionResult::Consume)
    }
}

fn refresh_machine_waila(
    nbt: &mut Compound,
    energy: i32,
    max_energy: i32,
    progress: i32,
    max_progress: i32,
    lines: Vec<String>,
) {
    let mut bars = Vec::with_capacity(2);
    bars.push(crate::waila::make_bar(
        format!("Energy: {energy}/{max_energy} FE"),
        energy,
        max_energy,
        "#F59E0B",
    ));
    if progress > 0 && max_progress > 0 {
        let pct = ((i64::from(progress) * 100) / i64::from(max_progress)).clamp(0, 100);
        bars.push(crate::waila::make_bar(
            format!("Progress: {pct}%"),
            progress,
            max_progress,
            "#4CAF50",
        ));
    }
    crate::waila::apply_open_waila(nbt, lines, bars);
}

fn refresh_infested_waila(nbt: &mut Compound, progress: u16) {
    let pct = ((u32::from(progress) * 100) / u32::from(INFESTED_MAX_PROGRESS)).clamp(0, 100);
    let mut lines = vec![format!("Progress: {pct}%")];
    if progress >= INFESTED_MAX_PROGRESS {
        lines.push("Output: String".to_owned());
    }
    let bars = vec![crate::waila::make_bar(
        format!("Infesting: {pct}%"),
        i32::from(progress),
        i32::from(INFESTED_MAX_PROGRESS),
        "#4CAF50",
    )];
    crate::waila::apply_open_waila(nbt, lines, bars);
}

fn refresh_end_cake_waila(nbt: &mut Compound, bites: i32) {
    let left = (END_CAKE_MAX_BITES - bites.clamp(0, END_CAKE_MAX_BITES)).max(0);
    let lines = vec![format!("Bites Left: {left}/{END_CAKE_MAX_BITES}")];
    let bars = vec![crate::waila::make_bar(
        format!("Bites: {left}/{END_CAKE_MAX_BITES}"),
        left,
        END_CAKE_MAX_BITES,
        "#A855F7",
    )];
    crate::waila::apply_open_waila(nbt, lines, bars);
}

#[mod_api::horizon_part]
impl BlockEntityPart for MechanicalHammerPart {
    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let cfg = current_config();
        ensure_items(&mut event.entity.items, 9);
        ensure_data(&mut event.entity.data);

        let max_e = cfg.mechanical_hammer_energy_storage as i32;
        let energy = read_nbt_energy(&event.entity.nbt).min(max_e);
        event.entity.data[DATA_ENERGY] = energy;
        event.entity.data[DATA_MAX_ENERGY] = max_e;
        event.entity.data[DATA_MAX_PROGRESS] = MECH_HAMMER_TOTAL_PROGRESS;
        event.entity.data[DATA_EXPORT_READY] = 0;

        let mode = event.entity.data[DATA_REDSTONE_MODE].clamp(0, 2) as u8;
        let powered = is_redstone_powered(host, event.pos);
        let input_id = event.entity.items[0].as_ref().map(|s| s.item().id(host));
        let waila_lines = input_id
            .as_deref()
            .map(|id| vec![format!("Crushing: {}", crate::waila::humanize_id(id))])
            .unwrap_or_default();
        if !redstone_allows(mode, powered) {
            let cur_p = event.entity.data[DATA_PROGRESS];
            refresh_machine_waila(
                &mut event.entity.nbt,
                energy,
                max_e,
                cur_p,
                MECH_HAMMER_TOTAL_PROGRESS,
                waila_lines,
            );
            set_hammer_running(host, event.pos, false);
            return;
        }

        let Some(in_id) = input_id.as_deref() else {
            event.entity.data[DATA_PROGRESS] = 0;
            refresh_machine_waila(
                &mut event.entity.nbt,
                energy,
                max_e,
                0,
                MECH_HAMMER_TOTAL_PROGRESS,
                Vec::new(),
            );
            set_hammer_running(host, event.pos, false);
            return;
        };
        let Some((res_id, res_spec)) =
            find_hammer_recipe(in_id).or_else(|| find_compressed_hammer_recipe(in_id))
        else {
            event.entity.data[DATA_PROGRESS] = 0;
            set_hammer_running(host, event.pos, false);
            return;
        };

        let (hammer_ok, eff) = match event.entity.items[1].as_ref() {
            Some(h) => {
                let hid = h.item().id(host);
                let ok = is_hammer_id(&hid) || is_compressed_hammer_id(&hid);
                let e = if ok {
                    enchant_level(host, Some(h), "minecraft:efficiency")
                } else {
                    0
                };
                (ok, e)
            }
            None => (false, 0),
        };
        if !hammer_ok {
            set_hammer_running(host, event.pos, false);
            return;
        }

        let cost = cfg.mechanical_hammer_energy_consumption as i32;
        if energy < cost {
            set_hammer_running(host, event.pos, false);
            return;
        }
        let new_energy = (energy - cost).max(0);
        write_nbt_energy(&mut event.entity.nbt, new_energy);
        event.entity.data[DATA_ENERGY] = new_energy;
        let cur_p = event.entity.data[DATA_PROGRESS];
        refresh_machine_waila(
            &mut event.entity.nbt,
            new_energy,
            max_e,
            cur_p,
            MECH_HAMMER_TOTAL_PROGRESS,
            waila_lines,
        );
        set_hammer_running(host, event.pos, true);

        let step = ((MECH_HAMMER_PROGRESS_INTERVAL as f32)
            * (1.0 + eff as f32 * EFFICIENCY_PER_LEVEL))
            .round() as i32;
        let next_p = event.entity.data[DATA_PROGRESS] + step;
        if next_p >= MECH_HAMMER_TOTAL_PROGRESS {
            let mut rng = Rng::new(
                (event.pos[0] as u64).wrapping_mul(131)
                    ^ (event.pos[2] as u64).wrapping_mul(977)
                    ^ (energy as u64),
            );
            let qty = roll_amount(res_spec, &mut rng).max(1);
            if insert_stack_into_range(
                host,
                &mut event.entity.items[..MECH_HAMMER_SLOTS],
                2,
                res_id,
                qty,
            ) {
                if let Some(in_s) = event.entity.items[0].as_mut() {
                    if in_s.count() <= 1 {
                        event.entity.items[0] = None;
                    } else {
                        let _ = in_s.set_count(in_s.count() - 1);
                    }
                }
                event.entity.data[DATA_PROGRESS] = 0;
                event.entity.data[DATA_EXPORT_READY] = 1;
            } else {
                event.entity.data[DATA_PROGRESS] = MECH_HAMMER_TOTAL_PROGRESS;
            }
        } else {
            event.entity.data[DATA_PROGRESS] = next_p;
        }

        if event.entity.items[2].is_some() {
            event.entity.data[DATA_EXPORT_READY] = 1;
        }
    }

    fn block_entity_tick_post(
        &self,
        host: &mut dyn ServerHost,
        event: &mut BlockEntityTickPostEvent<'_>,
    ) {
        let cfg = current_config();
        sync_and_pull_energy(host, event.entity, cfg.mechanical_hammer_energy_storage);
        export_down(host, event.entity);
    }

    fn screen(&self, _host: &dyn Host, _event: &mut ScreenEvent<'_>) -> Option<Screen> {
        let mut slots = vec![None; 9];
        slots[0] = Some([56.0, 35.0]); // input
        slots[1] = Some([80.0, 56.0]); // hammer
        slots[2] = Some([116.0, 35.0]); // output
        Some(Screen {
            width: 176.0,
            height: 166.0,
            slots,
            inventory_y: 84.0,
            inventory_x: 8.0,
            own_labels: true,
            own_background: false,
            recipe_book: None,
            recipe_book_toggle: None,
        })
    }

    fn screen_draw(&self, _host: &dyn ClientHost, event: &mut ScreenDrawEvent<'_>) {
        let [ox, oy] = event.origin;
        event
            .draw
            .text("Mechanical Hammer", [ox + 8.0, oy + 6.0], 0xFF40_4040, false);
        event
            .draw
            .text("Inventory", [ox + 8.0, oy + 72.0], 0xFF40_4040, false);

        let energy = event.data.get(DATA_ENERGY).copied().unwrap_or(0);
        let max_e = event
            .data
            .get(DATA_MAX_ENERGY)
            .copied()
            .unwrap_or(40_000)
            .max(1);
        let e_frac = (energy as f32 / max_e as f32).clamp(0.0, 1.0);
        event
            .draw
            .fill([ox + 15.0, oy + 19.0, 14.0, 48.0], 0xFF37_3737);
        event
            .draw
            .fill([ox + 16.0, oy + 20.0, 12.0, 46.0], 0xFF1E_1E1E);
        let eh = (46.0 * e_frac).round();
        if eh > 0.0 {
            event
                .draw
                .fill([ox + 16.0, oy + 20.0 + (46.0 - eh), 12.0, eh], 0xFFE5_3935);
        }

        let p = event.data.get(DATA_PROGRESS).copied().unwrap_or(0);
        let mp = event
            .data
            .get(DATA_MAX_PROGRESS)
            .copied()
            .unwrap_or(MECH_HAMMER_TOTAL_PROGRESS)
            .max(1);
        let p_frac = (p as f32 / mp as f32).clamp(0.0, 1.0);
        event
            .draw
            .fill([ox + 79.0, oy + 36.0, 30.0, 14.0], 0xFF37_3737);
        event
            .draw
            .fill([ox + 80.0, oy + 37.0, 28.0, 12.0], 0xFF1E_1E1E);
        let pw = (28.0 * p_frac).round();
        if pw > 0.0 {
            event
                .draw
                .fill([ox + 80.0, oy + 37.0, pw, 12.0], 0xFF4C_AF50);
        }
        draw_redstone_button(event, ox + 144.0, oy + 4.0, 26.0, 12.0);
    }

    fn screen_click(&self, _host: &dyn ClientHost, event: &mut ScreenClickEvent<'_>) -> Option<i32> {
        let [mx, my] = event.at;
        if (144.0..=170.0).contains(&mx) && (4.0..=16.0).contains(&my) {
            return Some(BTN_REDSTONE_MODE);
        }
        None
    }

    fn menu_button(&self, host: &mut dyn ServerHost, event: &mut MenuButtonEvent<'_>) {
        if event.context.id == BTN_REDSTONE_MODE {
            cycle_redstone_mode(&mut event.entity, host);
        }
    }

    fn screen_tooltip(&self, _host: &dyn ClientHost, event: &mut ScreenTooltipEvent<'_>) {
        let [mx, my] = event.at;
        if (15.0..=29.0).contains(&mx) && (19.0..=67.0).contains(&my) {
            let energy = event.data.get(DATA_ENERGY).copied().unwrap_or(0);
            let max_e = event.data.get(DATA_MAX_ENERGY).copied().unwrap_or(40_000);
            event.lines.push(format!("{energy} / {max_e} FE"));
        } else if (79.0..=109.0).contains(&mx) && (36.0..=50.0).contains(&my) {
            let p = event.data.get(DATA_PROGRESS).copied().unwrap_or(0);
            let mp = event
                .data
                .get(DATA_MAX_PROGRESS)
                .copied()
                .unwrap_or(MECH_HAMMER_TOTAL_PROGRESS)
                .max(1);
            let pct = (p as f32 / mp as f32 * 100.0).clamp(0.0, 100.0);
            event.lines.push(format!("Progress: {pct:.0}%"));
        } else if (144.0..=170.0).contains(&mx) && (4.0..=16.0).contains(&my) {
            let mode = event.data.get(DATA_REDSTONE_MODE).copied().unwrap_or(0);
            let (_, desc, _) = redstone_mode_label(mode);
            event.lines.push(format!("Redstone: {desc}"));
            event.lines.push("Click to cycle".to_owned());
        }
    }

    fn menu_quick_move(&self, _host: &mut dyn ServerHost, _event: &mut MenuQuickMoveEvent<'_>) -> Flow {
        // Let Horizon's own quickMoveStack move items between the player inventory and
        // ModContainer inputs [0, 1] / outputs [2]. Writing to entity.items and calling
        // event.stack.set_count(0) fails silently because ItemStack::count is NonZeroU32,
        // which would duplicate the stack when Flow::Cancel is returned.
        Flow::Continue
    }
}

// ===========================================================================
// Mechanical Sieve (27-slot container transport; 22 active slots: 0 in, 1 mesh, 2..22 out)
// ===========================================================================

pub struct MechanicalSievePart;

#[mod_api::horizon_part]
impl BlockPart for MechanicalSievePart {
    fn analog_output(&self, level: &dyn LevelHost, event: &mut AnalogOutputEvent) {
        let p3 = [event.pos.x, event.pos.y, event.pos.z];
        if let Some(nbt) = level.block_entity_data_at(p3) {
            let p = match nbt.get(&NBT_PROGRESS.into()) {
                Some(Tag::Int(n)) => *n,
                _ => 0,
            };
            event.output = ((p * 15) / 1000).clamp(0, 15);
        }
    }

    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let player = host.player(event.click.player)?;
        let level = player.level(host)?;
        let be = host.block_entity(level, event.click.pos)?;
        let _ = player.open_menu(host, be);
        Some(InteractionResult::Consume)
    }

    fn use_item_on(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseItemOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let player = host.player(event.click.player)?;
        let level = player.level(host)?;
        let be = host.block_entity(level, event.click.pos)?;
        let _ = player.open_menu(host, be);
        Some(InteractionResult::Consume)
    }
}

#[mod_api::horizon_part]
impl BlockEntityPart for MechanicalSievePart {
    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let cfg = current_config();
        ensure_items(&mut event.entity.items, 27);
        ensure_data(&mut event.entity.data);

        let max_e = cfg.mechanical_sieve_energy_storage as i32;
        let energy = read_nbt_energy(&event.entity.nbt).min(max_e);
        event.entity.data[DATA_ENERGY] = energy;
        event.entity.data[DATA_MAX_ENERGY] = max_e;
        event.entity.data[DATA_MAX_PROGRESS] = 1000;
        event.entity.data[DATA_EXPORT_READY] = 0;

        let mode = event.entity.data[DATA_REDSTONE_MODE].clamp(0, 2) as u8;
        let powered = is_redstone_powered(host, event.pos);
        let mesh_id = event.entity.items[1].as_ref().map(|s| s.item().id(host));
        let input_id = event.entity.items[0].as_ref().map(|s| s.item().id(host));
        let mut waila_lines = Vec::new();
        if let Some(mid) = mesh_id.as_deref().filter(|id| is_mesh_id(id)) {
            waila_lines.push(format!("Mesh: {}", crate::waila::humanize_id(mid)));
        }
        if let Some(in_id) = input_id.as_deref() {
            waila_lines.push(format!("Sieving: {}", crate::waila::humanize_id(in_id)));
        }
        if !redstone_allows(mode, powered) {
            let cur_p = event.entity.data[DATA_PROGRESS];
            refresh_machine_waila(
                &mut event.entity.nbt,
                energy,
                max_e,
                cur_p,
                1000,
                waila_lines,
            );
            return;
        }
        let Some(mid) = mesh_id.as_deref().filter(|id| is_mesh_id(id)) else {
            event.entity.data[DATA_PROGRESS] = 0;
            refresh_machine_waila(&mut event.entity.nbt, energy, max_e, 0, 1000, waila_lines);
            return;
        };
        let Some(in_id) = input_id.as_deref().filter(|id| has_sieve_recipes(mid, id, false)) else {
            event.entity.data[DATA_PROGRESS] = 0;
            refresh_machine_waila(&mut event.entity.nbt, energy, max_e, 0, 1000, waila_lines);
            return;
        };

        let cost = cfg.mechanical_sieve_energy_consumption as i32;
        if energy < cost {
            let cur_p = event.entity.data[DATA_PROGRESS];
            refresh_machine_waila(
                &mut event.entity.nbt,
                energy,
                max_e,
                cur_p,
                1000,
                waila_lines,
            );
            return;
        }
        let new_energy = (energy - cost).max(0);
        write_nbt_energy(&mut event.entity.nbt, new_energy);
        event.entity.data[DATA_ENERGY] = new_energy;
        let cur_p = event.entity.data[DATA_PROGRESS];
        refresh_machine_waila(
            &mut event.entity.nbt,
            new_energy,
            max_e,
            cur_p,
            1000,
            waila_lines,
        );

        let eff = enchant_level(host, event.entity.items[1].as_ref(), "minecraft:efficiency");
        let fortune = enchant_level(host, event.entity.items[1].as_ref(), "minecraft:fortune");
        let delta = MECHANICAL_SIEVE_INTERVAL * (1.0 + eff as f32 * EFFICIENCY_PER_LEVEL);
        let next_p = (event.entity.data[DATA_PROGRESS] as f32 / 1000.0) + delta;

        if next_p >= 0.99999 {
            let mut rng = Rng::new(
                (event.pos[0] as u64).wrapping_mul(313)
                    ^ (event.pos[2] as u64).wrapping_mul(733)
                    ^ (energy as u64),
            );
            let drops =
                roll_sieve_drops(mid, in_id, false, fortune, cfg.limit_moss_sieve_drops, &mut rng);
            let mut any_ok = drops.is_empty();
            for (rid, qty) in drops {
                if insert_stack_into_range(
                    host,
                    &mut event.entity.items[..MECH_SIEVE_SLOTS],
                    2,
                    rid,
                    qty,
                ) {
                    any_ok = true;
                }
            }
            if any_ok {
                if let Some(in_s) = event.entity.items[0].as_mut() {
                    if in_s.count() <= 1 {
                        event.entity.items[0] = None;
                    } else {
                        let _ = in_s.set_count(in_s.count() - 1);
                    }
                }
                event.entity.data[DATA_PROGRESS] = 0;
                event.entity.data[DATA_EXPORT_READY] = 1;
            } else {
                event.entity.data[DATA_PROGRESS] = 1000;
            }
        } else {
            event.entity.data[DATA_PROGRESS] = (next_p * 1000.0).round() as i32;
        }

        if event.entity.items[2..MECH_SIEVE_SLOTS]
            .iter()
            .any(Option::is_some)
        {
            event.entity.data[DATA_EXPORT_READY] = 1;
        }
    }

    fn block_entity_tick_post(
        &self,
        host: &mut dyn ServerHost,
        event: &mut BlockEntityTickPostEvent<'_>,
    ) {
        let cfg = current_config();
        sync_and_pull_energy(host, event.entity, cfg.mechanical_sieve_energy_storage);
        export_down(host, event.entity);
    }

    fn block_entity_submit(
        &self,
        _host: &dyn ClientHost,
        event: &mut BlockEntitySubmitEvent<'_>,
    ) {
        if let Some(mesh_stack) = event.entity.items.get(1).and_then(|s| s.as_ref()) {
            let short = if let Some(id) = crate::lookup_cached_item_id(mesh_stack.item()) {
                id.strip_prefix("exdeorum:").unwrap_or(id)
            } else {
                "string_mesh"
            };
            let sprite = format!("exdeorum:item/mesh/{short}");
            let (x0, x1, z0, z1, y) = (0.064, 0.936, 0.064, 0.936, 0.72);
            let _ = event.draw.quad(
                &sprite,
                [[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]],
                [0.0, 0.0, 16.0, 16.0],
                0xFF_FFFF,
            );
        }
        let _ = ItemDisplayContext::Fixed;
        event.draw.keep();
    }

    fn screen(&self, _host: &dyn Host, _event: &mut ScreenEvent<'_>) -> Option<Screen> {
        let mut slots = vec![None; 27];
        slots[0] = Some([28.0, 24.0]); // input
        slots[1] = Some([28.0, 52.0]); // mesh
        for idx in 0..20 {
            let col = (idx % 5) as f32;
            let row = (idx / 5) as f32;
            slots[2 + idx] = Some([72.0 + col * 18.0, 14.0 + row * 18.0]);
        }
        Some(Screen {
            width: 176.0,
            height: 186.0,
            slots,
            inventory_y: 104.0,
            inventory_x: 8.0,
            own_labels: true,
            own_background: false,
            recipe_book: None,
            recipe_book_toggle: None,
        })
    }

    fn screen_draw(&self, _host: &dyn ClientHost, event: &mut ScreenDrawEvent<'_>) {
        let [ox, oy] = event.origin;
        event
            .draw
            .text("Mech. Sieve", [ox + 8.0, oy + 6.0], 0xFF40_4040, false);
        event
            .draw
            .text("Inventory", [ox + 8.0, oy + 92.0], 0xFF40_4040, false);

        let energy = event.data.get(DATA_ENERGY).copied().unwrap_or(0);
        let max_e = event
            .data
            .get(DATA_MAX_ENERGY)
            .copied()
            .unwrap_or(40_000)
            .max(1);
        let e_frac = (energy as f32 / max_e as f32).clamp(0.0, 1.0);
        event
            .draw
            .fill([ox + 8.0, oy + 22.0, 12.0, 48.0], 0xFF37_3737);
        event
            .draw
            .fill([ox + 9.0, oy + 23.0, 10.0, 46.0], 0xFF1E_1E1E);
        let eh = (46.0 * e_frac).round();
        if eh > 0.0 {
            event
                .draw
                .fill([ox + 9.0, oy + 23.0 + (46.0 - eh), 10.0, eh], 0xFFE5_3935);
        }

        let p = event.data.get(DATA_PROGRESS).copied().unwrap_or(0);
        let p_frac = (p as f32 / 1000.0).clamp(0.0, 1.0);
        event
            .draw
            .fill([ox + 49.0, oy + 40.0, 20.0, 12.0], 0xFF37_3737);
        event
            .draw
            .fill([ox + 50.0, oy + 41.0, 18.0, 10.0], 0xFF1E_1E1E);
        let pw = (18.0 * p_frac).round();
        if pw > 0.0 {
            event
                .draw
                .fill([ox + 50.0, oy + 41.0, pw, 10.0], 0xFF4C_AF50);
        }
        draw_redstone_button(event, ox + 46.0, oy + 58.0, 26.0, 12.0);
    }

    fn screen_click(&self, _host: &dyn ClientHost, event: &mut ScreenClickEvent<'_>) -> Option<i32> {
        let [mx, my] = event.at;
        if (46.0..=72.0).contains(&mx) && (58.0..=70.0).contains(&my) {
            return Some(BTN_REDSTONE_MODE);
        }
        None
    }

    fn menu_button(&self, host: &mut dyn ServerHost, event: &mut MenuButtonEvent<'_>) {
        if event.context.id == BTN_REDSTONE_MODE {
            cycle_redstone_mode(&mut event.entity, host);
        }
    }

    fn screen_tooltip(&self, _host: &dyn ClientHost, event: &mut ScreenTooltipEvent<'_>) {
        let [mx, my] = event.at;
        if (8.0..=20.0).contains(&mx) && (22.0..=70.0).contains(&my) {
            let energy = event.data.get(DATA_ENERGY).copied().unwrap_or(0);
            let max_e = event.data.get(DATA_MAX_ENERGY).copied().unwrap_or(40_000);
            event.lines.push(format!("{energy} / {max_e} FE"));
        } else if (49.0..=69.0).contains(&mx) && (40.0..=52.0).contains(&my) {
            let p = event.data.get(DATA_PROGRESS).copied().unwrap_or(0);
            event.lines.push(format!("Progress: {}%", (p / 10).clamp(0, 100)));
        } else if (46.0..=72.0).contains(&mx) && (58.0..=70.0).contains(&my) {
            let mode = event.data.get(DATA_REDSTONE_MODE).copied().unwrap_or(0);
            let (_, desc, _) = redstone_mode_label(mode);
            event.lines.push(format!("Redstone: {desc}"));
            event.lines.push("Click to cycle".to_owned());
        }
    }

    fn menu_quick_move(&self, _host: &mut dyn ServerHost, _event: &mut MenuQuickMoveEvent<'_>) -> Flow {
        // Let Horizon's own quickMoveStack move items between the player inventory and
        // ModContainer inputs [0, 1] / outputs [2..22]. Writing to entity.items and calling
        // event.stack.set_count(0) fails silently because ItemStack::count is NonZeroU32,
        // which would duplicate the stack when Flow::Cancel is returned.
        Flow::Continue
    }
}

// ===========================================================================
// Infested Leaves (spreads to adjacent vanilla leaves every 40 ticks >= 9600)
// ===========================================================================

pub struct InfestedLeavesPart;

#[mod_api::horizon_part]
impl BlockPart for InfestedLeavesPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for InfestedLeavesPart {
    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let pos = event.pos;
        let progress = match event.entity.nbt.get(&NBT_PROGRESS.into()) {
            Some(Tag::Int(n)) => (*n).max(0) as u16,
            _ => 0,
        };
        let next_p = (progress + INFESTED_PROGRESS_INTERVAL).min(INFESTED_MAX_PROGRESS);
        if next_p != progress {
            event
                .entity
                .nbt
                .insert(NBT_PROGRESS.into(), Tag::Int(i32::from(next_p)));
            refresh_infested_waila(&mut event.entity.nbt, next_p);
            // Sync smoothly to clients so neighboring leaves visibly whiten as infestation grows.
            if progress == 0 || next_p == INFESTED_MAX_PROGRESS || next_p.is_multiple_of(800) {
                host.block_entity_sync(pos);
            }
        }
        if next_p >= INFESTED_SPREAD_THRESHOLD {
            let timer = match event.entity.nbt.get(&NBT_SPREAD_TIMER.into()) {
                Some(Tag::Int(n)) => *n,
                _ => 0,
            } + 1;
            if timer >= INFESTED_SPREAD_INTERVAL as i32 {
                event
                    .entity
                    .nbt
                    .insert(NBT_SPREAD_TIMER.into(), Tag::Int(0));
                let dim = host.dimension();
                if let Some(level) = host.level(dim) {
                    let mut rng = Rng::new(
                        (level.game_time(host).unwrap_or(0) as u64)
                            ^ (pos[0] as u64).wrapping_mul(73)
                            ^ (pos[2] as u64).wrapping_mul(151),
                    );
                    let ox = rng.next_range_u32(3) as i32 - 1;
                    let oy = rng.next_range_u32(3) as i32 - 1;
                    let oz = rng.next_range_u32(3) as i32 - 1;
                    let tpos = [pos[0] + ox, pos[1] + oy, pos[2] + oz];
                    if let Some(blk) = level.block(host, tpos) {
                        let bid = blk.id(host);
                        if bid.ends_with("_leaves")
                            && bid != "exdeorum:infested_leaves"
                            && let Some(inf_key) = host.block_key("exdeorum:infested_leaves")
                            && let Some(inf_state) = host.block_state_default(inf_key)
                        {
                            let _ = level.set_block(host, tpos, inf_state, BlockUpdateFlags::CLIENTS);
                            host.block_entity_sync(tpos);
                        }
                    }
                }
            } else {
                event
                    .entity
                    .nbt
                    .insert(NBT_SPREAD_TIMER.into(), Tag::Int(timer));
            }
        }
    }

    fn block_entity_submit(
        &self,
        _host: &dyn ClientHost,
        event: &mut BlockEntitySubmitEvent<'_>,
    ) {
        let progress = match event.entity.nbt.get(&NBT_PROGRESS.into()) {
            Some(Tag::Int(n)) => (*n).max(0) as f32,
            _ => 0.0,
        };
        let frac = (progress / f32::from(INFESTED_MAX_PROGRESS)).clamp(0.0, 1.0);
        // Lerp leaf green (0x5D8A38) -> pure silk white (0xFFFFFF) as infestation progresses.
        let r = (0x5D as f32 + (0xFF as f32 - 0x5D as f32) * frac).round().clamp(0.0, 255.0) as u32;
        let g = (0x8A as f32 + (0xFF as f32 - 0x8A as f32) * frac).round().clamp(0.0, 255.0) as u32;
        let b = (0x38 as f32 + (0xFF as f32 - 0x38 as f32) * frac).round().clamp(0.0, 255.0) as u32;
        let tint = (r << 16) | (g << 8) | b;

        let lo = -0.002_f32;
        let hi = 1.002_f32;
        let sprite = "minecraft:block/oak_leaves";
        let uv = [0.0, 0.0, 16.0, 16.0];
        // Top (+Y)
        event.draw.quad(sprite, [[lo, hi, lo], [lo, hi, hi], [hi, hi, hi], [hi, hi, lo]], uv, tint);
        // Bottom (-Y)
        event.draw.quad(sprite, [[lo, lo, hi], [lo, lo, lo], [hi, lo, lo], [hi, lo, hi]], uv, tint);
        // North (-Z)
        event.draw.quad(sprite, [[hi, hi, lo], [hi, lo, lo], [lo, lo, lo], [lo, hi, lo]], uv, tint);
        // South (+Z)
        event.draw.quad(sprite, [[lo, hi, hi], [lo, lo, hi], [hi, lo, hi], [hi, hi, hi]], uv, tint);
        // West (-X)
        event.draw.quad(sprite, [[lo, hi, lo], [lo, lo, lo], [lo, lo, hi], [lo, hi, hi]], uv, tint);
        // East (+X)
        event.draw.quad(sprite, [[hi, hi, hi], [hi, lo, hi], [hi, lo, lo], [hi, hi, lo]], uv, tint);
        event.draw.keep();
    }

    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        let mut tag = Compound::new();
        let p = match event.entity.nbt.get(&NBT_PROGRESS.into()) {
            Some(Tag::Int(n)) => *n,
            _ => 0,
        };
        tag.insert(NBT_PROGRESS.into(), Tag::Int(p));
        Some(tag)
    }
}

// ===========================================================================
// End Cake (eat to teleport to End; refill slices with Eyes of Ender)
// ===========================================================================

const NBT_BITES: &str = "ex_bites";
const END_CAKE_MAX_BITES: i32 = 6;

pub struct EndCakePart;

#[mod_api::horizon_part]
impl BlockEntityPart for EndCakePart {
    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        let mut tag = Compound::new();
        let bites = match event.entity.nbt.get(&NBT_BITES.into()) {
            Some(Tag::Int(n)) => (*n).clamp(0, END_CAKE_MAX_BITES),
            _ => 0,
        };
        tag.insert(NBT_BITES.into(), Tag::Int(bites));
        Some(tag)
    }

    fn block_entity_submit(
        &self,
        _host: &dyn ClientHost,
        event: &mut BlockEntitySubmitEvent<'_>,
    ) {
        let bites = match event.entity.nbt.get(&NBT_BITES.into()) {
            Some(Tag::Int(n)) => (*n).clamp(0, END_CAKE_MAX_BITES),
            _ => 0,
        };
        if bites <= 0 {
            event.draw.keep();
            return;
        }
        // Dark void cutout overlay proportional to eaten slices (0..6) on the cake top.
        let frac = bites as f32 / END_CAKE_MAX_BITES as f32;
        let x0 = 0.0625_f32;
        let x1 = x0 + (0.875_f32 * frac);
        let z0 = 0.0625_f32;
        let z1 = 0.9375_f32;
        let y = 0.502_f32;
        event.draw.quad(
            "minecraft:block/obsidian",
            [[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]],
            [0.0, 0.0, 16.0 * frac, 16.0],
            0x202020,
        );
        event.draw.keep();
    }
}

#[mod_api::horizon_part]
impl BlockPart for EndCakePart {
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

impl EndCakePart {
    fn handle_use(
        host: &mut dyn ServerHost,
        click: &BlockClick<'_>,
    ) -> Option<InteractionResult> {
        let player = host.player(click.player)?;
        let level = player.level(host)?;
        let pos = click.pos;
        let held_id = click.stack.as_ref().map(|s| s.item().id(host));
        let is_creative = player.game_mode(host) == Some(GameMode::Creative);
        let at = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5];

        let mut bites = 0_i32;
        if let Some(be) = host.block_entity(level, pos)
            && let Some(nbt) = be.data(host)
            && let Some(Tag::Int(n)) = nbt.get(&NBT_BITES.into())
        {
            bites = (*n).clamp(0, END_CAKE_MAX_BITES);
        }

        if held_id.as_deref() == Some("minecraft:ender_eye") {
            if bites <= 0 {
                return Some(InteractionResult::Pass);
            }
            if let Some(be) = host.block_entity(level, pos) {
                let mut nbt = be.data(host).unwrap_or_default();
                nbt.insert(NBT_BITES.into(), Tag::Int(bites - 1));
                refresh_end_cake_waila(&mut nbt, bites - 1);
                let _ = be.replace_data(host, nbt);
                host.block_entity_sync(pos);
            }
            level.play_sound(
                host,
                "minecraft:entity.enderman.teleport",
                at,
                SoundSource::Blocks,
                0.7,
                1.2,
            );
            if !is_creative
                && let Some(hs) = click.stack.cloned()
                && let Some(slot) = player.selected_slot(host)
            {
                let _ = player.set_inventory_slot(host, slot as u32, hs.shrink(1));
            }
            return Some(InteractionResult::Success);
        }

        if bites >= END_CAKE_MAX_BITES {
            level.play_sound(
                host,
                "minecraft:block.note_block.bass",
                at,
                SoundSource::Blocks,
                0.6,
                0.7,
            );
            return Some(InteractionResult::Success);
        }

        if let Some(be) = host.block_entity(level, pos) {
            let mut nbt = be.data(host).unwrap_or_default();
            nbt.insert(NBT_BITES.into(), Tag::Int((bites + 1).min(END_CAKE_MAX_BITES)));
            refresh_end_cake_waila(&mut nbt, (bites + 1).min(END_CAKE_MAX_BITES));
            let _ = be.replace_data(host, nbt);
            host.block_entity_sync(pos);
        }

        level.play_sound(
            host,
            "minecraft:entity.enderman.teleport",
            at,
            SoundSource::Blocks,
            1.0,
            1.0,
        );
        level.level_event(host, 2003, pos, 0);

        // Build vanilla 5x5 obsidian End spawn platform if the End dimension is loaded,
        // because `teleport_to_level` does not generate ground at the destination.
        if let Some(end_level) = host.level("minecraft:the_end")
            && let Some(obs_key) = host.block_key("minecraft:obsidian")
            && let Some(obs_state) = host.block_state_default(obs_key)
            && let Some(air_key) = host.block_key("minecraft:air")
            && let Some(air_state) = host.block_state_default(air_key)
        {
            for dx in -2..=2 {
                for dz in -2..=2 {
                    let _ = end_level.set_block(
                        host,
                        [100 + dx, 48, dz],
                        obs_state,
                        BlockUpdateFlags::CLIENTS,
                    );
                    for dy in 1..=3 {
                        let _ = end_level.set_block(
                            host,
                            [100 + dx, 48 + dy, dz],
                            air_state,
                            BlockUpdateFlags::CLIENTS,
                        );
                    }
                }
            }
        }

        let player_ent = player.entity();
        let _ = player_ent.teleport_to_level(
            host,
            "minecraft:the_end",
            [100.5, 49.0, 0.5],
            Some([90.0, 0.0]),
        );
        Some(InteractionResult::Success)
    }
}
