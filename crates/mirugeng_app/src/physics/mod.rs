//! Mikro-voksel parçacık ve katı kütle (rigid body / Gravity Gun) fizik modülü.

mod particles;
mod rigid_body;

#[allow(unused_imports)]
pub use rigid_body::{CarveBodyResult, ClusterImpact, FallingClusterBody, ScrapeEvent};

const GRAVITY_MPS2: f32 = -14.8;

pub struct DebrisSystem {
    cubes: Vec<particles::DebrisCube>,
    drops: Vec<particles::ItemDrop>,
    falling_bodies: Vec<FallingClusterBody>,
    next_body_id: i32,
    next_sub_id: i32,
    rng: u64,
    dirty_gpu: bool,
    /// Sabit 1/60 s fizik adımı için biriken kare süresi.
    step_accum: f32,
}

impl DebrisSystem {
    pub fn new(seed: u64) -> Self {
        Self {
            cubes: Vec::with_capacity(256),
            drops: Vec::with_capacity(64),
            falling_bodies: Vec::new(),
            next_body_id: 1,
            next_sub_id: 1,
            rng: seed ^ 0xD3B1_5A91_7C33_4421,
            dirty_gpu: false,
            step_accum: 0.0,
        }
    }
}
