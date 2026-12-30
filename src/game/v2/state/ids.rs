//! Stable dense ids and arena storage.
//!
//! Ids are intentionally small `u32` newtypes. Construction order must stay
//! identical to the reference body/fixture/joint layout because solver behavior
//! depends on discovery and creation order.

use std::ops::Index;

macro_rules! define_id {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub u32);

        impl $name {
            #[inline]
            pub const fn new(index: u32) -> Self {
                Self(index)
            }

            #[inline]
            pub const fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}

define_id!(BodyId, "Dense runtime body id.");
define_id!(FixtureId, "Dense runtime fixture id.");
define_id!(JointId, "Dense runtime joint id.");
define_id!(ContactId, "Dense persistent contact id.");
define_id!(MapBodyId, "Stable compiled map body id.");
define_id!(MapFixtureId, "Stable compiled map fixture id.");

/// Dense append-only arena. Indices are stable and match construction order.
#[derive(Clone, Debug)]
pub struct Arena<T> {
    items: Vec<T>,
}

impl<T> Default for Arena<T> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<T> Arena<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            items: Vec::with_capacity(capacity),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[inline]
    pub fn push(&mut self, item: T) -> u32 {
        let index = self.items.len() as u32;
        self.items.push(item);
        index
    }

    #[inline]
    pub fn get(&self, index: u32) -> Option<&T> {
        self.items.get(index as usize)
    }

    #[inline]
    pub fn get_mut(&mut self, index: u32) -> Option<&mut T> {
        self.items.get_mut(index as usize)
    }

    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter()
    }

    #[inline]
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.items.iter_mut()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn as_slice(&self) -> &[T] {
        &self.items
    }

    pub fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.items
    }
}

impl<T> Index<u32> for Arena<T> {
    type Output = T;

    #[inline]
    fn index(&self, index: u32) -> &Self::Output {
        &self.items[index as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_indices_are_append_order() {
        let mut arena: Arena<&str> = Arena::new();
        assert_eq!(arena.push("a"), 0);
        assert_eq!(arena.push("b"), 1);
        assert_eq!(arena.get(1), Some(&"b"));
        *arena.get_mut(0).unwrap() = "a2";
        assert_eq!(arena[0], "a2");
        assert_eq!(arena.len(), 2);
        arena.clear();
        assert!(arena.is_empty());
    }
}
