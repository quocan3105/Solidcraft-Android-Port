//! Galaxy Tab S8 thermal governor, adaptive refresh-rate pacer, and bounded kernel worker pool.
//!
//! Snapdragon 8 Gen 1 (Adreno 730 + 1× Cortex-X2 + 3× Cortex-A710 + 4× Cortex-A510) throttles
//! sharply if all 8 cores and 120Hz full-res MSAA run continuously. This module:
//! - Maps Android's `PowerManager.THERMAL_STATUS_*` into [`ThermalTier`].
//! - Installs a bounded [`solidcore_par::Pool`] (4 threads when cool, 3 warm, 2 hot) so heavy CAD
//!   booleans/meshing stay on performance/medium cores without saturating the whole SoC.
//! - Steps down display refresh rate (120Hz active -> 60Hz idle/warm -> 48Hz hot) and moving
//!   render scale only while the camera moves, snapping back to crisp native 2560×1600 at rest.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use solidcore_par::{Pool, STACK};
use solidcraft_ui_egui::device_heat::{DeviceHeat, HeatLevel};

/// Drop from 120Hz to 60Hz after this much idle time without touch/pen/animation activity.
const IDLE_REFRESH_DELAY: Duration = Duration::from_millis(1500);

/// Android `PowerManager` thermal buckets tuned for tablet sustained CAD workloads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThermalTier {
    /// `THERMAL_STATUS_NONE` (0) or `THERMAL_STATUS_LIGHT` (1).
    #[default]
    Cool,
    /// `THERMAL_STATUS_MODERATE` (2).
    Warm,
    /// `THERMAL_STATUS_SEVERE` (3) or higher.
    Hot,
}

impl ThermalTier {
    /// Map Android `PowerManager.getCurrentThermalStatus()` value into a tier.
    pub fn from_android_status(status: i32) -> Self {
        match status {
            ..=1 => Self::Cool,
            2 => Self::Warm,
            3.. => Self::Hot,
        }
    }

    /// Maximum kernel worker threads for this thermal state.
    pub fn worker_threads(self, total_cores: usize) -> usize {
        let half = (total_cores / 2).max(2);
        match self {
            Self::Cool => half.min(4),
            Self::Warm => half.min(3),
            Self::Hot => 2,
        }
    }

    /// The most frames a second the screen draws in this state (the display's own maximum, 120 on
    /// the Tab S8, when cool).
    pub fn refresh_cap_hz(self) -> u32 {
        match self {
            Self::Cool => 120,
            Self::Warm => 60,
            Self::Hot => 48,
        }
    }

    /// The level the view's thermometer shows.
    pub fn level(self) -> HeatLevel {
        match self {
            Self::Cool => HeatLevel::Normal,
            Self::Warm => HeatLevel::Warm,
            Self::Hot => HeatLevel::Hot,
        }
    }

    /// Moving-frame render scale (`None` = native 1.0). Settled frames always draw at 1.0.
    pub fn motion_scale(self, screen_pixels: f32) -> Option<f32> {
        let hi_res = screen_pixels.is_finite() && screen_pixels >= 2_500_000.0;
        match (self, hi_res) {
            (Self::Cool, true) => Some(0.90),
            (Self::Cool, false) => None,
            (Self::Warm, true) => Some(0.80),
            (Self::Warm, false) => Some(0.85),
            (Self::Hot, true) => Some(0.70),
            (Self::Hot, false) => Some(0.75),
        }
    }

    /// Moving-frame triangle error budget in physical pixels (`Frame::coarse_lod_px`).
    pub fn motion_lod_px(self) -> f32 {
        match self {
            Self::Cool => 2.0,
            Self::Warm => 3.0,
            Self::Hot => 4.0,
        }
    }
}

/// Bounded worker pool shared with `solidcore_par` whose active thread count adapts to thermal state.
pub struct ThermalPool {
    max_threads: AtomicUsize,
}

impl ThermalPool {
    pub const fn new(initial: usize) -> Self {
        Self { max_threads: AtomicUsize::new(initial) }
    }

    pub fn set_max_threads(&self, n: usize) {
        self.max_threads.store(n.max(1), Ordering::Relaxed);
    }
}

impl Pool for ThermalPool {
    fn threads(&self) -> usize {
        self.max_threads.load(Ordering::Relaxed).max(1)
    }

    fn run(&self, copies: usize, work: &(dyn Fn(usize) + Sync)) -> Vec<bool> {
        if copies == 0 {
            return Vec::new();
        }
        let limit = self.threads().min(copies);
        if limit <= 1 {
            return (0..copies).map(|i| catch_unwind(AssertUnwindSafe(|| work(i))).is_ok()).collect();
        }
        let done: Vec<AtomicBool> = (0..copies).map(|_| AtomicBool::new(false)).collect();
        let next = AtomicUsize::new(0);
        let run_loop = || loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= copies {
                break;
            }
            if catch_unwind(AssertUnwindSafe(|| work(i))).is_ok()
                && let Some(slot) = done.get(i)
            {
                slot.store(true, Ordering::Relaxed);
            }
        };
        std::thread::scope(|scope| {
            let mut helpers = Vec::with_capacity(limit.saturating_sub(1));
            for idx in 1..limit {
                if let Ok(handle) = std::thread::Builder::new().name(format!("solidcraft-par-{idx}")).stack_size(STACK).spawn_scoped(scope, run_loop)
                {
                    helpers.push(handle);
                }
            }
            run_loop();
            for handle in helpers {
                let _ = handle.join();
            }
        });
        done.into_iter().map(|b| b.load(Ordering::Relaxed)).collect()
    }
}

static THERMAL_POOL: ThermalPool = ThermalPool::new(4);

/// Install the thermal-bounded worker pool once at Android app startup.
pub fn install_worker_pool() {
    let cores = std::thread::available_parallelism().map_or(4, usize::from);
    THERMAL_POOL.set_max_threads(ThermalTier::Cool.worker_threads(cores));
    let _ = solidcore_par::install(&THERMAL_POOL);
}

/// Tracks thermal state and UI/camera activity to pace refresh rate and GPU load.
pub struct ThermalGovernor {
    tier: ThermalTier,
    total_cores: usize,
    last_activity: Instant,
    last_refresh_hz: Option<f32>,
}

impl Default for ThermalGovernor {
    fn default() -> Self {
        let total_cores = std::thread::available_parallelism().map_or(4, usize::from);
        Self { tier: ThermalTier::Cool, total_cores, last_activity: Instant::now(), last_refresh_hz: None }
    }
}

impl ThermalGovernor {
    pub fn tier(&self) -> ThermalTier {
        self.tier
    }

    pub fn set_status(&mut self, status: i32) {
        let next = ThermalTier::from_android_status(status);
        self.tier = next;
        THERMAL_POOL.set_max_threads(next.worker_threads(self.total_cores));
    }

    /// Tell the view's thermometer (`device_heat`) the level and what is slowed down at it.
    pub fn describe(&self, heat: &mut DeviceHeat) {
        heat.level = self.tier.level();
        heat.refresh_hz = self.tier.refresh_cap_hz();
        heat.threads = self.tier.worker_threads(self.total_cores);
    }

    /// Returns `Some(fps)` only when the target refresh rate changes (`0.0` = adaptive 120Hz max).
    pub fn target_refresh_hz(&mut self, active_now: bool) -> Option<f32> {
        if active_now {
            self.last_activity = Instant::now();
        }
        let target = match self.tier {
            ThermalTier::Cool => {
                if self.last_activity.elapsed() >= IDLE_REFRESH_DELAY {
                    60.0
                } else {
                    0.0
                }
            }
            tier => tier.refresh_cap_hz() as f32,
        };
        if self.last_refresh_hz == Some(target) {
            None
        } else {
            self.last_refresh_hz = Some(target);
            Some(target)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermal_status_maps_to_tiers_and_worker_caps() {
        assert_eq!(ThermalTier::from_android_status(0), ThermalTier::Cool);
        assert_eq!(ThermalTier::from_android_status(1), ThermalTier::Cool);
        assert_eq!(ThermalTier::from_android_status(2), ThermalTier::Warm);
        assert_eq!(ThermalTier::from_android_status(3), ThermalTier::Hot);
        assert_eq!(ThermalTier::from_android_status(6), ThermalTier::Hot);

        assert_eq!(ThermalTier::Cool.worker_threads(8), 4);
        assert_eq!(ThermalTier::Warm.worker_threads(8), 3);
        assert_eq!(ThermalTier::Hot.worker_threads(8), 2);
    }

    #[test]
    fn governor_drops_refresh_when_idle_or_throttled_without_redundant_updates() {
        let mut gov = ThermalGovernor::default();
        assert_eq!(gov.target_refresh_hz(true), Some(0.0));
        assert_eq!(gov.target_refresh_hz(true), None, "unchanged tier emits no JNI update");
        gov.last_activity = Instant::now() - Duration::from_secs(2);
        assert_eq!(gov.target_refresh_hz(false), Some(60.0));
        gov.set_status(2);
        assert_eq!(gov.target_refresh_hz(true), None, "warm stays capped at 60Hz even when active");
        gov.set_status(3);
        assert_eq!(gov.target_refresh_hz(true), Some(48.0));
    }

    #[test]
    fn the_thermometer_says_the_tier_and_what_it_limits() {
        let mut gov = ThermalGovernor { total_cores: 8, ..Default::default() };
        let mut heat = DeviceHeat { battery_tenths: Some(301), ..Default::default() };
        for (status, level, hz, threads) in [(0, HeatLevel::Normal, 120, 4), (2, HeatLevel::Warm, 60, 3), (4, HeatLevel::Hot, 48, 2)] {
            gov.set_status(status);
            gov.describe(&mut heat);
            assert_eq!((heat.level, heat.refresh_hz, heat.threads), (level, hz, threads));
        }
        assert_eq!(heat.battery_tenths, Some(301), "the battery's temperature is told apart");
    }

    #[test]
    fn bounded_pool_runs_every_item_and_catches_panics() {
        let pool = ThermalPool::new(3);
        let hits: Vec<AtomicUsize> = (0..16).map(|_| AtomicUsize::new(0)).collect();
        let ok = pool.run(16, &|i| {
            assert_ne!(i, 5, "simulated item panic");
            hits[i].fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(ok.len(), 16);
        assert!(!ok[5]);
        assert!(ok.iter().enumerate().filter(|(i, _)| *i != 5).all(|(_, v)| *v));
        assert_eq!(hits[5].load(Ordering::Relaxed), 0);
        assert!(hits.iter().enumerate().filter(|(i, _)| *i != 5).all(|(_, c)| c.load(Ordering::Relaxed) == 1));
    }
}
