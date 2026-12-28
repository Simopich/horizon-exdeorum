//! Server configuration matching `EConfig.java` defaults and bounds.

pub const DEFAULT_CONFIG_TOML: &str = r#"# Ex Deorum for Horizon — server configuration
simultaneous_sieve_usage = true
simultaneous_sieve_range = 2
simultaneous_compressed_sieve_usage = true
barrel_progress_step = 0.004
sieve_interval = 1
limit_moss_sieve_drops = true
allow_water_bottle_transfer = true
barrels_collect_rain_water = true
crucibles_collect_rain_water = true
mechanical_sieve_energy_storage = 40000
mechanical_sieve_energy_consumption = 40
mechanical_hammer_energy_storage = 40000
mechanical_hammer_energy_consumption = 20
"#;

#[derive(Debug, Clone)]
pub struct GameplayConfig {
    pub simultaneous_sieve_usage: bool,
    pub simultaneous_sieve_range: i32,
    pub simultaneous_compressed_sieve_usage: bool,
    pub barrel_progress_step: f32,
    pub sieve_interval: u64,
    pub limit_moss_sieve_drops: bool,
    pub allow_water_bottle_transfer: bool,
    pub barrels_collect_rain_water: bool,
    pub crucibles_collect_rain_water: bool,
    pub mechanical_sieve_energy_storage: u32,
    pub mechanical_sieve_energy_consumption: u32,
    pub mechanical_hammer_energy_storage: u32,
    pub mechanical_hammer_energy_consumption: u32,
}

impl Default for GameplayConfig {
    fn default() -> Self {
        Self {
            simultaneous_sieve_usage: true,
            simultaneous_sieve_range: 2,
            simultaneous_compressed_sieve_usage: true,
            barrel_progress_step: 0.004,
            sieve_interval: 1,
            limit_moss_sieve_drops: true,
            allow_water_bottle_transfer: true,
            barrels_collect_rain_water: true,
            crucibles_collect_rain_water: true,
            mechanical_sieve_energy_storage: 40_000,
            mechanical_sieve_energy_consumption: 40,
            mechanical_hammer_energy_storage: 40_000,
            mechanical_hammer_energy_consumption: 20,
        }
    }
}

impl GameplayConfig {
    /// Parses simple `key = value` TOML lines with safe bounds clamping.
    pub fn parse(text: &str) -> Self {
        let mut cfg = Self::default();
        for raw in text.lines() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() || line.starts_with('[') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim();
            match key {
                "simultaneous_sieve_usage" => {
                    if let Ok(b) = val.parse::<bool>() {
                        cfg.simultaneous_sieve_usage = b;
                    }
                }
                "simultaneous_sieve_range" => {
                    if let Ok(n) = val.parse::<i32>() {
                        cfg.simultaneous_sieve_range = n.clamp(0, 6);
                    }
                }
                "simultaneous_compressed_sieve_usage" => {
                    if let Ok(b) = val.parse::<bool>() {
                        cfg.simultaneous_compressed_sieve_usage = b;
                    }
                }
                "barrel_progress_step" => {
                    if let Ok(f) = val.parse::<f32>()
                        && f.is_finite()
                    {
                        cfg.barrel_progress_step = f.clamp(0.0, 1.0);
                    }
                }
                "sieve_interval" => {
                    if let Ok(n) = val.parse::<u64>() {
                        cfg.sieve_interval = n.min(200);
                    }
                }
                "limit_moss_sieve_drops" => {
                    if let Ok(b) = val.parse::<bool>() {
                        cfg.limit_moss_sieve_drops = b;
                    }
                }
                "allow_water_bottle_transfer" => {
                    if let Ok(b) = val.parse::<bool>() {
                        cfg.allow_water_bottle_transfer = b;
                    }
                }
                "barrels_collect_rain_water" => {
                    if let Ok(b) = val.parse::<bool>() {
                        cfg.barrels_collect_rain_water = b;
                    }
                }
                "crucibles_collect_rain_water" => {
                    if let Ok(b) = val.parse::<bool>() {
                        cfg.crucibles_collect_rain_water = b;
                    }
                }
                "mechanical_sieve_energy_storage" => {
                    if let Ok(n) = val.parse::<u32>() {
                        cfg.mechanical_sieve_energy_storage = n;
                    }
                }
                "mechanical_sieve_energy_consumption" => {
                    if let Ok(n) = val.parse::<u32>() {
                        cfg.mechanical_sieve_energy_consumption = n;
                    }
                }
                "mechanical_hammer_energy_storage" => {
                    if let Ok(n) = val.parse::<u32>() {
                        cfg.mechanical_hammer_energy_storage = n;
                    }
                }
                "mechanical_hammer_energy_consumption" => {
                    if let Ok(n) = val.parse::<u32>() {
                        cfg.mechanical_hammer_energy_consumption = n;
                    }
                }
                _ => {}
            }
        }
        cfg
    }
}
