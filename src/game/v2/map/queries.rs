//! Static query metadata compiled once per map.

use super::layout::MapLayout;
use crate::game::map::MapFile;
use crate::game::v2::physics::floor_team_for_name;
use crate::game::v2::state::ids::{MapBodyId, MapFixtureId};

/// Precomputed lookup data for gameplay queries that only depend on the map.
#[derive(Clone, Debug, Default)]
pub struct StaticQueryCache {
    /// Map bodies tagged as team floors (red/blue).
    pub floor_bodies: Vec<MapBodyId>,
    /// Cap-zone fixture marks `(fixture, (cap_index, cap_type))` in reference
    /// overwrite order.
    pub cap_fixture_marks: Vec<(MapFixtureId, (i32, i32))>,
    /// Candidate map bodies for grapple queries. Fixture-level `no_grapple`
    /// filtering still happens during the query.
    pub grapple_candidates: Vec<MapBodyId>,
}

impl StaticQueryCache {
    pub fn from_map_and_layout(map: &MapFile, layout: &MapLayout) -> Self {
        let mut floor_bodies = Vec::new();
        let mut grapple_candidates = Vec::new();
        for (index, body) in layout.bodies.iter().enumerate() {
            let body_id = MapBodyId::new(index as u32);
            if floor_team_for_name(&body.name) != 0 {
                floor_bodies.push(body_id);
            }
            if !body.fixtures.is_empty() {
                grapple_candidates.push(body_id);
            }
        }

        let mut cap_fixture_marks: Vec<(MapFixtureId, (i32, i32))> = Vec::new();
        for (cap_index, cap) in map.cap_zones.iter().enumerate() {
            if cap.fixture < 0 || (cap.fixture as usize) >= map.physics.fixtures.len() {
                continue;
            }
            let fixture_id = MapFixtureId::new(cap.fixture as u32);
            let mark = (cap_index as i32, cap.zone_type as i32);
            if let Some(entry) = cap_fixture_marks
                .iter_mut()
                .find(|(existing, _)| *existing == fixture_id)
            {
                entry.1 = mark;
            } else {
                cap_fixture_marks.push((fixture_id, mark));
            }
        }

        Self {
            floor_bodies,
            cap_fixture_marks,
            grapple_candidates,
        }
    }

    pub fn cap_mark_for_fixture(&self, fixture: MapFixtureId) -> Option<(i32, i32)> {
        self.cap_fixture_marks
            .iter()
            .find(|(existing, _)| *existing == fixture)
            .map(|(_, mark)| *mark)
    }
}
