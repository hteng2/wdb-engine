//! Compiled immutable map data shared by all V2 ticks.

use super::layout::MapLayout;
use super::queries::StaticQueryCache;
use crate::game::map::MapFile;
use crate::game::simulation::normalized_physics_arc;
use serde_json::Value;
use std::sync::Arc;

/// Immutable map data compiled once per map.
#[derive(Clone)]
pub struct CompiledMap {
    map: Arc<MapFile>,
    normalized_physics: Arc<Value>,
    layout: MapLayout,
    queries: StaticQueryCache,
}

impl CompiledMap {
    pub fn new(map: &MapFile) -> Self {
        let map = Arc::new(map.clone());
        let normalized_physics = normalized_physics_arc(&map);
        let layout = MapLayout::from_map(&map);
        let queries = StaticQueryCache::from_map_and_layout(&map, &layout);
        Self {
            map,
            normalized_physics,
            layout,
            queries,
        }
    }

    pub fn map(&self) -> &MapFile {
        &self.map
    }

    pub fn map_arc(&self) -> Arc<MapFile> {
        Arc::clone(&self.map)
    }

    pub fn normalized_physics(&self) -> &Value {
        &self.normalized_physics
    }

    pub fn layout(&self) -> &MapLayout {
        &self.layout
    }

    pub fn queries(&self) -> &StaticQueryCache {
        &self.queries
    }

    pub fn body_count(&self) -> usize {
        self.layout.bodies.len()
    }

    pub fn fixture_count(&self) -> usize {
        self.layout.fixtures.len()
    }

    pub fn joint_count(&self) -> usize {
        self.layout.joints.len()
    }
}
