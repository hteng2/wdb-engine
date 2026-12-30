//! Dense generation-stamped persistent contact table.
//!
//! Lookup is a fixture-pair matrix; records keep creation order so solver
//! traversal matches the reference contact list order.

use crate::game::v2::state::ids::{ContactId, FixtureId};

/// Canonical fixture pair key. Ordering is normalized by fixture id for lookup;
/// discovery/orientation order is preserved by the record itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContactKey {
    pub first: FixtureId,
    pub second: FixtureId,
}

impl ContactKey {
    pub fn new(a: FixtureId, b: FixtureId) -> Self {
        if a <= b {
            Self {
                first: a,
                second: b,
            }
        } else {
            Self {
                first: b,
                second: a,
            }
        }
    }
}

#[derive(Clone, Debug)]
struct ContactEntry<T> {
    key: ContactKey,
    value: T,
}

/// Dense contact table keyed by fixture pairs.
#[derive(Clone, Debug)]
pub struct ContactTable<T> {
    fixture_count: usize,
    generation: u32,
    cell_generation: Vec<u32>,
    cell_index: Vec<u32>,
    records: Vec<ContactEntry<T>>,
    order: Vec<usize>,
}

impl<T> Default for ContactTable<T> {
    fn default() -> Self {
        Self::new(0)
    }
}

impl<T> ContactTable<T> {
    pub fn new(fixture_count: usize) -> Self {
        let cells = fixture_count.saturating_mul(fixture_count);
        Self {
            fixture_count,
            generation: 0,
            cell_generation: vec![0; cells],
            cell_index: vec![u32::MAX; cells],
            records: Vec::new(),
            order: Vec::new(),
        }
    }

    pub fn fixture_count(&self) -> usize {
        self.fixture_count
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Start a new step generation. Capacity is retained.
    pub fn begin_step(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            self.cell_generation.fill(0);
            self.generation = 1;
        }
        self.records.clear();
        self.order.clear();
    }

    #[inline]
    fn cell(&self, key: ContactKey) -> Option<usize> {
        let first = key.first.index();
        let second = key.second.index();
        if first >= self.fixture_count || second >= self.fixture_count {
            return None;
        }
        Some(first * self.fixture_count + second)
    }

    #[inline]
    fn live_index(&self, cell: usize) -> Option<usize> {
        if self.cell_generation[cell] == self.generation {
            let index = self.cell_index[cell];
            if index != u32::MAX {
                return Some(index as usize);
            }
        }
        None
    }

    pub fn get(&self, key: ContactKey) -> Option<&T> {
        let cell = self.cell(key)?;
        let index = self.live_index(cell)?;
        self.records.get(index).map(|entry| &entry.value)
    }

    pub fn get_mut(&mut self, key: ContactKey) -> Option<&mut T> {
        let cell = self.cell(key)?;
        let index = self.live_index(cell)?;
        self.records.get_mut(index).map(|entry| &mut entry.value)
    }

    pub fn get_by_id(&self, id: ContactId) -> Option<&T> {
        self.records.get(id.index()).map(|entry| &entry.value)
    }

    /// Insert a new record or replace the value for an existing key. Existing
    /// entries keep their creation position in the solver order.
    pub fn insert_or_replace(&mut self, key: ContactKey, value: T) -> ContactId {
        if let Some(cell) = self.cell(key) {
            if let Some(existing) = self.live_index(cell) {
                if let Some(entry) = self.records.get_mut(existing) {
                    entry.value = value;
                    return ContactId::new(existing as u32);
                }
            }
            let index = self.records.len();
            self.records.push(ContactEntry { key, value });
            self.order.push(index);
            self.cell_generation[cell] = self.generation;
            self.cell_index[cell] = index as u32;
            return ContactId::new(index as u32);
        }

        // Out-of-range fixture ids still get a stable id; they simply cannot be
        // looked up by key. This keeps malformed maps diagnosable rather than
        // panicking inside the hot path.
        let index = self.records.len();
        self.records.push(ContactEntry { key, value });
        self.order.push(index);
        ContactId::new(index as u32)
    }

    pub fn entries(&self) -> impl Iterator<Item = (ContactKey, &T)> {
        self.order
            .iter()
            .filter_map(|&index| self.records.get(index))
            .map(|entry| (entry.key, &entry.value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_preserves_creation_order_and_collapses_key_orientation() {
        let mut table: ContactTable<u32> = ContactTable::new(4);
        table.begin_step();
        let first =
            table.insert_or_replace(ContactKey::new(FixtureId::new(1), FixtureId::new(2)), 10);
        let second =
            table.insert_or_replace(ContactKey::new(FixtureId::new(0), FixtureId::new(3)), 20);
        assert_eq!(first, ContactId::new(0));
        assert_eq!(second, ContactId::new(1));

        // Reversed orientation resolves to the same record in place.
        let same =
            table.insert_or_replace(ContactKey::new(FixtureId::new(2), FixtureId::new(1)), 11);
        assert_eq!(same, first);
        assert_eq!(table.len(), 2);
        let order: Vec<ContactKey> = table.entries().map(|(key, _)| key).collect();
        assert_eq!(
            order,
            vec![
                ContactKey::new(FixtureId::new(1), FixtureId::new(2)),
                ContactKey::new(FixtureId::new(0), FixtureId::new(3))
            ]
        );
        assert_eq!(table.get_by_id(first), Some(&11));
    }

    #[test]
    fn begin_step_clears_without_reallocating() {
        let mut table: ContactTable<u32> = ContactTable::new(2);
        table.begin_step();
        table.insert_or_replace(ContactKey::new(FixtureId::new(0), FixtureId::new(1)), 7);
        let before = table.records.capacity();
        table.begin_step();
        assert!(table.is_empty());
        assert_eq!(table.records.capacity(), before);
        assert!(table
            .get(ContactKey::new(FixtureId::new(0), FixtureId::new(1)))
            .is_none());
    }
}
